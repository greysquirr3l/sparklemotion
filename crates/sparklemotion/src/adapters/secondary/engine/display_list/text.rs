//! Text: glyph runs from a Parley layout.
//!
//! Parley lays text out in device pixels (`layout.scale()`), and a run knows its font, size,
//! baseline and glyphs. Each Parley run becomes one [`GlyphRunItem`] in CSS pixels, with the
//! glyph ids and pen positions relative to the run's baseline origin. The colour and the text
//! shadows come from the element the run belongs to (its brush id), not from the inline root
//! that owns the layout. The decorations come from that element and from the ancestors whose
//! boxes cover the text.
//!
//! Inline-element backgrounds are drawn here too, run by run, as Blitz does: a run's box is its
//! advance wide and its font's ascent plus descent tall.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::Arc;

use blitz_dom::node::TextBrush;
use blitz_dom::{BaseDocument, Node, NodeId, local_name};
use parley::{Layout, PositionedLayoutItem};
use style::computed_values::position::T as Position;
use style::computed_values::text_decoration_style::T as DecorationStyle;
use style::values::computed::{Length, LengthPercentage, TextDecorationLength, TextDecorationLine};
use style::values::generics::text::GenericTextDecorationLength;

use crate::adapters::secondary::engine::query::domain_id;
use crate::domain::fill::{Fill, FillItem};
use crate::domain::font::{FontSynthesis, FontVariation};
use crate::domain::geometry::{Point, Px, Rect, RoundedRect, Size};
use crate::domain::ids::{GlyphId, NodeId as DomainNode, ResourceId};
use crate::domain::item::DisplayItem;
use crate::domain::shadow::TextShadow;
use crate::domain::text::{
    DecorationLine, DecorationStyle as DomainDecoration, GlyphRunItem, PositionedGlyph,
    TextDecoration,
};

use super::MAX_LIST;
use super::clip_text::ClipRun;
use super::diagnostics::{DiagnosticKind, Diagnostics};
use super::geometry::finite;
use super::{Ctx, color};
use crate::domain::color::Rgba;

fn empty_variations() -> Arc<[FontVariation]> {
    Arc::from([])
}

/// The axis values of runs, shared between runs of one font at the same coordinates.
#[derive(Default)]
struct VariationCache(HashMap<(ResourceId, Vec<i16>), Arc<[FontVariation]>>);

impl VariationCache {
    fn list(
        &mut self,
        ctx: &mut Ctx<'_>,
        resource: ResourceId,
        node: DomainNode,
        coords: Vec<i16>,
    ) -> Arc<[FontVariation]> {
        if coords.iter().all(|c| *c == 0) {
            return empty_variations();
        }
        let key = (resource, coords);
        if let Some(shared) = self.0.get(&key) {
            return Arc::clone(shared);
        }
        let listed = ctx
            .resources
            .font_facts(resource)
            .and_then(|f| f.variations(&key.1));
        let list: Arc<[FontVariation]> = if let Some(v) = listed {
            v.into()
        } else {
            // The font has axes the file does not describe, so the values cannot be named. The
            // run keeps its glyphs and loses the axes.
            ctx.diag.note(DiagnosticKind::FontSynthesisDropped, node);
            empty_variations()
        };
        self.0.insert(key, Arc::clone(&list));
        list
    }
}

/// What a run's element contributes: colour, shadows, and the decorations covering it.
struct RunStyle {
    color: Rgba,
    background: Option<Rgba>,
    shadows: Arc<[TextShadow]>,
    decorations: Vec<Spec>,
}

/// One decoration of an ancestor box, before it is placed on a run.
struct Spec {
    line: TextDecorationLine,
    style: DecorationStyle,
    color: Rgba,
    thickness: TextDecorationLength,
    underline_offset: Option<LengthPercentage>,
}

fn run_style(
    doc: &BaseDocument,
    diag: &mut Diagnostics,
    id: NodeId,
    root: NodeId,
    clips_to_text: bool,
    quirks: bool,
) -> Option<RunStyle> {
    let node = doc.get_node(id)?;
    let style = node.primary_styles()?;
    let current = style.clone_color();
    // An element that clips its background to its text paints it cut to the glyphs instead.
    let background = if id == root || clips_to_text {
        None
    } else {
        let c = color::resolve(&style.get_background().background_color, &current);
        (c.a > 0.0).then_some(c)
    };
    let listed = &style.get_inherited_text().text_shadow.0;
    if listed.len() > MAX_LIST {
        diag.note(DiagnosticKind::ListTruncated, domain_id(id));
    }
    let shadows: Arc<[TextShadow]> = listed
        .iter()
        .take(MAX_LIST)
        .map(|s| TextShadow {
            offset_x: Px(finite(s.horizontal.px())),
            offset_y: Px(finite(s.vertical.px())),
            blur: Px(finite(s.blur.px()).max(0.0)),
            color: color::resolve(&s.color, &current),
        })
        .collect();
    // `text-decoration-*` does not inherit; a decoration on an ancestor box covers the text of
    // its descendants, so walk up from the run's element collecting the boxes that set one. The
    // walk goes past the inline root, because the decoration of the block that holds the text
    // covers it as well, and it stops at an out-of-flow box, because the text inside an
    // out-of-flow box does not take the decorations of the ancestors above it.
    let drawn = TextDecorationLine::UNDERLINE
        | TextDecorationLine::OVERLINE
        | TextDecorationLine::LINE_THROUGH;
    // In quirks mode a decoration does not propagate into a table (the quirks standard,
    // §3.11): the table's own decoration still covers its text, but the decorations of the
    // boxes above it do not, so the walk stops at a table.
    let mut decorations = Vec::new();
    let mut at = Some(id);
    let mut steps = 0_u32;
    while let Some(n) = at.and_then(|i| doc.get_node(i)) {
        steps += 1;
        if steps > 4096 {
            break;
        }
        if let Some(s) = n.primary_styles() {
            let t = s.get_text();
            if !s.clone_display().is_contents() && t.text_decoration_line.intersects(drawn) {
                let own = s.clone_color();
                decorations.push(Spec {
                    line: t.text_decoration_line,
                    style: t.text_decoration_style,
                    color: t
                        .text_decoration_color
                        .as_absolute()
                        .map_or_else(|| color::rgba(&own), color::rgba),
                    thickness: t.text_decoration_thickness.clone(),
                    underline_offset: s.get_inherited_text().text_underline_offset.non_auto(),
                });
            }
            if matches!(s.clone_position(), Position::Absolute | Position::Fixed) {
                break;
            }
            if quirks && is_table(n) {
                break;
            }
        }
        at = n.parent;
    }
    // The decorations are painted in the order they are collected, so the outermost one goes
    // first and the element's own decoration ends up on top of it, as it does in Chrome.
    decorations.reverse();
    Some(RunStyle {
        color: color::rgba(&current),
        background,
        shadows,
        decorations,
    })
}

/// Whether the node is a table element.
///
/// A decoration does not propagate into a table in quirks mode, so the walk that collects the
/// decorations of the ancestors stops at one.
fn is_table(node: &Node) -> bool {
    node.data
        .downcast_element()
        .is_some_and(|element| element.name.local == local_name!("table"))
}

fn thickness(spec: &TextDecorationLength, from_font: f32, font_size: f32) -> f32 {
    let raw = match spec {
        GenericTextDecorationLength::LengthPercentage(lp) => {
            finite(lp.resolve(Length::new(font_size)).px())
        }
        GenericTextDecorationLength::FromFont => from_font,
        GenericTextDecorationLength::Auto => font_size / 10.0,
    };
    raw.max(1.0)
}

const fn domain_decoration_style(s: DecorationStyle) -> Option<DomainDecoration> {
    match s {
        DecorationStyle::Solid => Some(DomainDecoration::Solid),
        DecorationStyle::Double => Some(DomainDecoration::Double),
        DecorationStyle::Dotted => Some(DomainDecoration::Dotted),
        DecorationStyle::Dashed => Some(DomainDecoration::Dashed),
        DecorationStyle::Wavy => Some(DomainDecoration::Wavy),
        DecorationStyle::MozNone => None,
    }
}

/// Emits the runs of `layout` for the inline root `root`. `origin` is where the layout's own
/// origin sits in document pixels. Returns the runs, with their boxes, when some element clips
/// its background to text, for `clip_text` to cut the backgrounds to.
pub(super) fn emit_layout(
    ctx: &mut Ctx<'_>,
    layout: &Layout<TextBrush>,
    root: NodeId,
    origin: Point,
) -> Vec<ClipRun> {
    let mut clip_runs = Vec::new();
    let scale = layout.scale();
    if !(scale.is_finite() && scale > 0.0) {
        return clip_runs;
    }
    let collect = !ctx.clip_text.is_empty();
    let doc = ctx.doc;
    let mut styles: HashMap<NodeId, Option<RunStyle>> = HashMap::new();
    let mut shapes = VariationCache::default();
    for line in layout.lines() {
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(run_box) = item else {
                continue;
            };
            let owner = run_box.style().brush.id;
            let style = match styles.entry(owner) {
                Entry::Occupied(e) => e.into_mut(),
                Entry::Vacant(v) => {
                    let clips = ctx.clip_text.contains_key(&owner);
                    let made = run_style(doc, &mut ctx.diag, owner, root, clips, ctx.quirks);
                    if let Some(s) = &made {
                        ctx.charge(s.shadows.len());
                    }
                    v.insert(made)
                }
            };
            if ctx.refused() {
                return clip_runs;
            }
            let Some(style) = style.as_ref() else {
                continue;
            };
            let run = run_box.run();
            let metrics = run.font_metrics();
            let (offset, baseline, advance) =
                (run_box.offset(), run_box.baseline(), run_box.advance());
            let origin_here = Point::new(
                Px(origin.x.0 + finite(offset / scale)),
                Px(origin.y.0 + finite(baseline / scale)),
            );
            let node = domain_id(owner);
            let line_box = line_box(origin, (offset, baseline, advance), metrics, scale);
            inline_background(ctx, node, style.background, line_box);

            let font = run.font();
            let Ok(resource) = ctx
                .resources
                .font(font.data.id(), font.index, font.data.data())
            else {
                ctx.diag.note(DiagnosticKind::ResourceBudget, node);
                continue;
            };
            let synthesis = run.synthesis();
            let coords: Vec<i16> = run
                .normalized_coords()
                .iter()
                .map(|c| c.to_bits())
                .collect();
            let variations = shapes.list(ctx, resource, node, coords);
            let size = finite(run.font_size() / scale);
            let Some(glyphs) = collect_glyphs(ctx, &run_box, scale) else {
                return clip_runs;
            };
            let length = finite(advance / scale);
            let decorations = decorations_for(
                style,
                size,
                length,
                scale,
                &Metrics {
                    ascent: metrics.ascent,
                    underline_offset: metrics.underline_offset,
                    underline_size: metrics.underline_size,
                    strikethrough_size: metrics.strikethrough_size,
                },
            );
            let item = GlyphRunItem {
                node,
                font: resource,
                synthesis: FontSynthesis {
                    embolden: synthesis.embolden(),
                    skew_degrees: synthesis.skew().map(finite),
                },
                variations,
                size: Px(size),
                origin: origin_here,
                glyphs,
                color: style.color,
                decorations,
                shadows: Arc::clone(&style.shadows),
            };
            if collect {
                clip_runs.push(ClipRun::new(owner, item.clone(), line_box));
            }
            ctx.emit(DisplayItem::GlyphRun(item));
        }
    }
    clip_runs
}

/// A run's line box in document pixels: its advance wide, from the ascent to the descent.
/// The tuple is the run's offset, baseline and advance in layout units.
fn line_box(
    origin: Point,
    (offset, baseline, advance): (f32, f32, f32),
    metrics: &parley::layout::FontMetrics,
    scale: f32,
) -> Rect {
    let to_px = |v: f32| Px(finite(v / scale));
    Rect::new(
        Point::new(
            Px(origin.x.0 + finite(offset / scale)),
            Px(origin.y.0 + finite((baseline - metrics.ascent) / scale)),
        ),
        Size::new(to_px(advance), to_px(metrics.ascent + metrics.descent)),
    )
}

/// An inline element's background colour behind one of its runs, as Blitz paints it.
fn inline_background(ctx: &mut Ctx<'_>, node: DomainNode, colour: Option<Rgba>, line_box: Rect) {
    if let Some(colour) = colour {
        ctx.emit(DisplayItem::Fill(FillItem {
            node,
            shape: RoundedRect::square(line_box),
            fill: Fill::Solid(colour),
        }));
    }
}

/// The glyphs of a run, charged to the payload before they are kept. `None` when the build is
/// refused.
fn collect_glyphs(
    ctx: &mut Ctx<'_>,
    run_box: &parley::layout::GlyphRun<'_, TextBrush>,
    scale: f32,
) -> Option<Vec<PositionedGlyph>> {
    let (offset, baseline) = (run_box.offset(), run_box.baseline());
    // Stop collecting one glyph past the room left, so a run cannot allocate more than the
    // payload cap before the build is refused.
    let glyphs: Vec<PositionedGlyph> = run_box
        .positioned_glyphs()
        .take(ctx.room().saturating_add(1))
        .map(|g| PositionedGlyph {
            id: GlyphId(g.id),
            x: Px(finite((g.x - offset) / scale)),
            y: Px(finite((g.y - baseline) / scale)),
        })
        .collect();
    ctx.charge(glyphs.len()).then_some(glyphs)
}

/// The font metrics decorations are placed with, in device pixels.
struct Metrics {
    ascent: f32,
    underline_offset: f32,
    underline_size: f32,
    strikethrough_size: f32,
}

fn decorations_for(
    style: &RunStyle,
    size: f32,
    length: f32,
    scale: f32,
    m: &Metrics,
) -> Vec<TextDecoration> {
    let mut out = Vec::new();
    for spec in &style.decorations {
        let Some(line_style) = domain_decoration_style(spec.style) else {
            continue;
        };
        let line = |line, thick: f32, top: f32| TextDecoration {
            line,
            style: line_style,
            color: spec.color,
            thickness: Px(thick),
            offset: Px(top),
            start: Px(0.0),
            length: Px(length),
        };
        if spec.line.contains(TextDecorationLine::UNDERLINE) {
            let t = thickness(&spec.thickness, m.underline_size / scale, size);
            let extra = spec
                .underline_offset
                .as_ref()
                .map_or(0.0, |lp| finite(lp.resolve(Length::new(size)).px()));
            let base = if spec.underline_offset.is_some() {
                0.0
            } else {
                m.underline_offset / scale
            };
            out.push(line(DecorationLine::Underline, t, finite(-(base - extra))));
        }
        if spec.line.contains(TextDecorationLine::OVERLINE) {
            let t = thickness(&spec.thickness, m.underline_size / scale, size);
            out.push(line(
                DecorationLine::Overline,
                t,
                finite(-(m.ascent / scale + t)),
            ));
        }
        if spec.line.contains(TextDecorationLine::LINE_THROUGH) {
            let t = thickness(&spec.thickness, m.strikethrough_size / scale, size);
            out.push(line(
                DecorationLine::LineThrough,
                t,
                finite(-(m.ascent / scale / 3.0 + t / 2.0)),
            ));
        }
    }
    out
}

/// A marker or input layout needs the owner node of its glyph runs to be a real element; the
/// helper gives the domain id of a Blitz node.
pub(super) fn owner(id: NodeId) -> DomainNode {
    domain_id(id)
}
