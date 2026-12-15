//! `background-clip: text`: which elements clip their background to their text, and painting
//! those backgrounds cut to the glyphs.
//!
//! Stylo's servo build only knows `border-box`, `padding-box`, `content-box` and `border-area`
//! for `background-clip`; `text` fails to parse and the declaration is discarded. The gradient
//! text idiom (`color: transparent; background-clip: text`) would then paint a solid gradient
//! where the text should be.
//!
//! With the CSS shim (the default), the declaration reaches the cascade as
//! `--sparklemotion-background-clip: text`, so the elements are found from their computed style, whatever
//! stylesheet the rule came from, pseudo-elements included. Without the shim the builder falls
//! back to the CSS text it can reach: `<style>` elements and `style` attributes, each rule
//! matched with its own selector. That fallback misses `<link>`ed sheets and paints nothing
//! for the elements it finds rather than a block.
//!
//! An element found paints its background through a [`ClipShape::Text`] of its own glyph runs:
//! a block over its border box, an inline element over the box of its runs. The runs are known
//! only once the text is laid out, so the background is emitted after them and moved before.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use blitz_dom::{BaseDocument, NodeId, local_name};
use style::properties::ComputedValues;
use style::values::specified::box_::DisplayOutside;

use super::Ctx;
use super::background;
use super::geometry::BoxGeom;
use crate::adapters::secondary::css_shim::{BACKGROUND_CLIP_PROPERTY, CLIP_TEXT_LAYERS};
use crate::adapters::secondary::engine::query::domain_id;
use crate::domain::clip::{ClipShape, TextClip};
use crate::domain::geometry::Rect;
use crate::domain::text::GlyphRunItem;

/// Where the builder learns which elements clip to text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    /// The shim's custom property, in the computed style.
    Shim,
    /// The CSS text of the document, for a document read without the shim.
    Css,
    /// No stylesheet clips to text.
    None,
}

/// A glyph run of an inline layout, the element that owns its text, and the box of the run.
pub(super) struct ClipRun {
    pub(super) owner: NodeId,
    pub(super) run: GlyphRunItem,
    pub(super) area: Rect,
}

impl ClipRun {
    pub(super) const fn new(owner: NodeId, run: GlyphRunItem, area: Rect) -> Self {
        Self { owner, run, area }
    }
}

/// Which background layers of an element clip to its text, by layer index (0 the topmost),
/// repeating as CSS lists do: `padding-box, text` clips the second layer (and the fourth) to
/// text. The other layers paint as usual, with the clip the engine computed for them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TextLayers(Vec<bool>);

impl TextLayers {
    /// Every layer.
    fn all() -> Self {
        Self(vec![true])
    }

    /// The layers a `--sparklemotion-background-clip` list clips to text, or `None` when it clips none.
    fn parse(value: &str) -> Option<Self> {
        let layers: Vec<bool> = value
            .split(',')
            .map(|layer| layer.trim().eq_ignore_ascii_case("text"))
            .collect();
        layers.contains(&true).then_some(Self(layers))
    }

    /// True when layer `index` clips to text.
    pub(super) fn is_text(&self, index: usize) -> bool {
        index
            .checked_rem(self.0.len())
            .and_then(|i| self.0.get(i))
            .copied()
            .unwrap_or(false)
    }
}

/// The elements with a background layer clipped to text, and which layers.
pub(super) fn elements(doc: &BaseDocument, source: Source) -> HashMap<NodeId, TextLayers> {
    match source {
        Source::Shim => from_style(doc),
        Source::Css => from_css(doc)
            .into_iter()
            .map(|id| (id, TextLayers::all()))
            .collect(),
        Source::None => HashMap::new(),
    }
}

/// The elements, and their `::before` and `::after`, whose computed style clips to text.
fn from_style(doc: &BaseDocument) -> HashMap<NodeId, TextLayers> {
    let mut found = HashMap::new();
    let Ok(all) = doc.query_selector_all("*") else {
        return found;
    };
    for id in all {
        let pseudo = doc.get_node(id).map_or_default(|n| [n.before(), n.after()]);
        for node in std::iter::once(id).chain(pseudo.into_iter().flatten()) {
            // Only a styled box paints a background. Asking for an unstyled one (in `<head>`,
            // under `display: none`) makes Blitz style it outside layout, which Stylo asserts on.
            // The shim pads `background-clip` beside each clip to text, so a shorter list means a
            // later `background` or `background-clip` won the cascade and the clip is off.
            let padded = doc
                .get_node(node)
                .and_then(|n| n.primary_styles())
                .is_some_and(|s| s.get_background().background_clip.0.len() >= CLIP_TEXT_LAYERS);
            if !padded {
                continue;
            }
            let value = doc.resolved_style_value(node, BACKGROUND_CLIP_PROPERTY);
            if let Some(layers) = TextLayers::parse(&value) {
                found.insert(node, layers);
            }
        }
    }
    found
}

/// Paints the background of each element in `ctx.clip_text` that owns some of `runs`, cut to
/// those runs' glyphs, and moves it to `at`, before the runs. `root` is the inline root the runs
/// belong to; it paints over `root_geom`, an inline element over the box of its runs.
pub(super) fn paint(
    ctx: &mut Ctx<'_>,
    at: usize,
    root: NodeId,
    root_geom: &BoxGeom,
    runs: Vec<ClipRun>,
) {
    // Each run goes to the nearest element from its owner up that clips.
    let mut owners: Vec<NodeId> = Vec::new();
    let mut grouped: HashMap<NodeId, (Vec<GlyphRunItem>, Vec<Rect>)> = HashMap::new();
    for ClipRun { owner, run, area } in runs {
        let Some(clipper) = clipping_ancestor(ctx, owner) else {
            continue;
        };
        let entry = grouped.entry(clipper).or_insert_with(|| {
            owners.push(clipper);
            (Vec::new(), Vec::new())
        });
        entry.0.push(run);
        entry.1.push(area);
    }
    let doc = ctx.doc;
    for owner in owners {
        let Some((runs, areas)) = grouped.remove(&owner) else {
            continue;
        };
        let Some(node) = doc.get_node(owner) else {
            continue;
        };
        let Some(styles) = node.primary_styles() else {
            continue;
        };
        let Some(layers) = ctx.clip_text.get(&owner).cloned() else {
            continue;
        };
        let style: &ComputedValues = &styles;
        let inline = style.clone_display().outside() == DisplayOutside::Inline;
        // A block that holds the text in nested blocks paints its own box, piece by piece, so
        // the pieces make one background; it was visited before them, so its origin is known.
        let block_origin = ctx.contexts.get(&owner).map(|c| c.origin);
        let boxes: Vec<BoxGeom> = match (owner == root, inline, block_origin) {
            (true, _, _) => vec![*root_geom],
            (false, false, Some(origin)) => vec![BoxGeom::of(node, style, origin)],
            _ => sliced(&line_pieces(&areas)),
        };
        let Some(bounds) = boxes.iter().map(|g| g.border.rect).reduce(union_of) else {
            continue;
        };
        let id = domain_id(owner);
        let clip = TextClip {
            runs: Arc::from(runs),
            bounds,
        };
        ctx.emit_before(at, |ctx| {
            ctx.push_clip(id, ClipShape::Text(clip));
            for geom in &boxes {
                background::paint_layers(
                    ctx,
                    node,
                    style,
                    geom,
                    id,
                    background::Layers::Text(&layers),
                );
            }
            ctx.pop_clip();
        });
    }
}

/// An inline element's runs merged into one piece per line, in order: runs that share a top
/// (to half a pixel) are on one line.
fn line_pieces(areas: &[Rect]) -> Vec<Rect> {
    let mut pieces: Vec<Rect> = Vec::new();
    for area in areas {
        match pieces.last_mut() {
            Some(last) if (last.origin.y.0 - area.origin.y.0).abs() < 0.5 => {
                *last = union_of(*last, *area);
            }
            _ => pieces.push(*area),
        }
    }
    pieces
}

/// The background boxes of an inline element's line pieces, as CSS slices them
/// (`box-decoration-break: slice`): the pieces laid end to end make one box, as wide as all of
/// them, and each piece shows its part of it. So `background-size: 42%` covers 42% of the whole
/// text, not of each line.
fn sliced(pieces: &[Rect]) -> Vec<BoxGeom> {
    let total: f32 = pieces.iter().map(|p| p.size.width.0).sum();
    let mut before = 0.0_f32;
    pieces
        .iter()
        .map(|piece| {
            let whole = Rect::from_xywh(
                piece.origin.x.0 - before,
                piece.origin.y.0,
                total,
                piece.size.height.0,
            );
            before += piece.size.width.0;
            BoxGeom::square(whole)
        })
        .collect()
}

/// The nearest of `owner` and its ancestors whose background clips to text. Past the inline root
/// too: a block that clips can hold its text in nested blocks.
fn clipping_ancestor(ctx: &Ctx<'_>, owner: NodeId) -> Option<NodeId> {
    let mut current = Some(owner);
    let mut steps = 0_usize;
    while let Some(id) = current {
        if ctx.clip_text.contains_key(&id) {
            return Some(id);
        }
        if steps > ctx.max_items {
            return None;
        }
        steps = steps.saturating_add(1);
        current = ctx.doc.get_node(id).and_then(|n| n.parent);
    }
    None
}

fn union_of(a: Rect, b: Rect) -> Rect {
    let left = a.origin.x.0.min(b.origin.x.0);
    let top = a.origin.y.0.min(b.origin.y.0);
    let right = a.right().0.max(b.right().0);
    let bottom = a.bottom().0.max(b.bottom().0);
    Rect::from_xywh(left, top, right - left, bottom - top)
}

/// The elements the CSS text of the document declares a clip to text for.
fn from_css(doc: &BaseDocument) -> HashSet<NodeId> {
    // CSS read without the shim is not split into layers: every layer clips.
    let mut found = HashSet::new();
    if let Ok(styles) = doc.query_selector_all("style") {
        for id in styles {
            let Some(node) = doc.get_node(id) else {
                continue;
            };
            let css = node.text_content();
            for selector in selectors(&css) {
                if let Ok(matches) = doc.query_selector_all(&selector) {
                    found.extend(matches);
                }
            }
        }
    }
    if let Ok(styled) = doc.query_selector_all("[style]") {
        for id in styled {
            let declares = doc
                .get_node(id)
                .and_then(|n| n.attr(local_name!("style")))
                .is_some_and(|value| positions(value).next().is_some());
            if declares {
                found.insert(id);
            }
        }
    }
    found
}

/// The selectors of the rules in `css` that declare a clip to text.
fn selectors(css: &str) -> Vec<String> {
    let mut out = Vec::new();
    for at in positions(css) {
        let before = css.get(..at).unwrap_or_default();
        let Some(open) = before.rfind('{') else {
            continue;
        };
        let head = before.get(..open).unwrap_or_default();
        let start = head.rfind(['{', '}', ';']).map_or(0, |i| i + 1);
        let selector = head.get(start..).unwrap_or_default().trim();
        if !selector.is_empty() && !selector.starts_with('@') {
            out.push(selector.to_owned());
        }
    }
    out
}

/// Byte offsets of every `background-clip: text` declaration in `css`, vendor prefix included.
fn positions(css: &str) -> impl Iterator<Item = usize> + '_ {
    let lower = css.to_ascii_lowercase();
    let mut from = 0;
    std::iter::from_fn(move || {
        loop {
            let found = from + lower.get(from..)?.find("background-clip")?;
            from = found + "background-clip".len();
            let rest = lower.get(from..)?.trim_start();
            let Some(value) = rest.strip_prefix(':') else {
                continue;
            };
            let value = value.trim_start();
            let ends = value.get(4..).and_then(|t| t.chars().next());
            if value.starts_with("text")
                && ends.is_none_or(|c| matches!(c, ';' | '}' | '!') || c.is_whitespace())
            {
                return Some(found);
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_with_a_clip_to_text_gives_its_selector() {
        let css = "a{color:red}.hero h1,.t{color:transparent;-webkit-background-clip:text;background-clip : text !important}\
                   @media (min-width:1px){.m{background-clip:text}}.no{background-clip:border-box}.text{background-clip:textual}";
        assert_eq!(selectors(css), [".hero h1,.t", ".hero h1,.t", ".m"]);
    }

    #[test]
    fn a_declaration_at_the_end_of_the_text_counts() {
        assert_eq!(positions("x{background-clip:text").count(), 1);
        assert_eq!(positions("x{background-clip:content-box}").count(), 0);
    }
}
