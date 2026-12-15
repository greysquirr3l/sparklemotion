//! Decides, item by item, whether GPUI can paint a display item natively or whether it has to
//! go through the raster layer.
//!
//! The rules come from the T04 spike (`docs/spikes/gpui-paint.md`, feature table). They are
//! deliberately conservative: when native painting would differ from CSS, the answer is raster.
//!
//! | Feature | Verdict |
//! |---|---|
//! | solid fill, per-corner circular radii | native |
//! | linear gradient, two stops, sRGB or Oklab, not repeating | native |
//! | multi-stop linear gradient running along an axis, sRGB or Oklab, ends long enough for the radii | native (split into two-stop quads, `domain::split`) |
//! | other multi-stop, radial, conic, repeating gradient | raster |
//! | border, one colour and one style over the visible sides, solid, or dashed 3px or wider with as many dashes as Chrome draws | native |
//! | solid border with per-side colours and square corners | native (four trapezoids) |
//! | per-side colours with radii or a non-solid style, dashed under 3px or with another dash count than Chrome, dotted/double/groove/ridge/inset/outset, elliptical radii | raster |
//! | box shadows (any number, inset or outset) | native |
//! | text shadow with a blur | raster |
//! | text shadow without a blur | native (the glyphs again, offset and recoloured) |
//! | glyph run, image, path fill or stroke | native (paint of a path follows its fill) |
//! | rectangular clip | native |
//! | rounded clip, path clip | raster |
//! | opacity below 1 on a context with at most one primitive that is not an image | native (per-primitive) |
//! | opacity below 1 on a context whose only primitive is an image | raster (GPUI fades images only through its private element opacity, found in T09) |
//! | opacity below 1 on a context with several items | raster (no group opacity) |
//! | filter, backdrop-filter, blend mode, mask, transform on a subtree | raster |
//!
//! Everything inside a raster clip or stacking context is rasterised with it, so it gets
//! [`RasterReason::InsideRasterGroup`].

use super::border::{BorderItem, BorderStyle};
use super::clip::ClipShape;
use super::color::ColorSpace;
use super::dashes;
use super::display_list::DisplayList;
use super::fill::{Fill, FillItem, LinearGradient, Repeat};
use super::geometry::{CornerRadii, Px, Radius, Rect, RoundedRect};
use super::item::DisplayItem;
use super::path::PathPaint;
use super::split::linear_pieces;
use super::stacking::{BlendMode, PushStackingContextItem};
use super::{image::ImageItem, shadow::BoxShadowItem, text::GlyphRunItem};

/// Where an item is painted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Decision {
    /// Stock GPUI primitives paint it.
    Native,
    /// The raster layer paints it, for the given reason.
    Raster(RasterReason),
}

impl Decision {
    /// True for [`Decision::Native`].
    #[must_use]
    pub const fn is_native(self) -> bool {
        matches!(self, Self::Native)
    }
}

/// Why an item cannot be painted natively.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RasterReason {
    /// A linear gradient with three or more stops.
    MultiStopGradient,
    /// A radial gradient.
    RadialGradient,
    /// A conic gradient.
    ConicGradient,
    /// A repeating gradient.
    RepeatingGradient,
    /// Gradient stops interpolated in a space other than sRGB or Oklab.
    GradientInterpolationSpace,
    /// Visible border sides have different colours.
    PerSideBorderColors,
    /// Visible border sides have different styles.
    MixedBorderStyles,
    /// A border style GPUI's quad cannot draw (dotted, double, groove, ridge, inset, outset), or
    /// draws with another pattern than Chrome (dashed under 3px, or with another dash count).
    UnsupportedBorderStyle,
    /// A corner radius with different horizontal and vertical axes.
    EllipticalRadii,
    /// A blurred `text-shadow` on a glyph run.
    TextShadow,
    /// A clip with rounded corners.
    RoundedClip,
    /// A clip along an arbitrary path.
    PathClip,
    /// Opacity below 1 on a context holding more than one item.
    GroupOpacity,
    /// Opacity below 1 on a context whose only primitive is an image. GPUI's `paint_image` has
    /// no opacity argument, and the element opacity it reads is crate-private.
    ImageOpacity,
    /// A `filter` list.
    Filter,
    /// A `backdrop-filter` list.
    BackdropFilter,
    /// A blend mode other than normal.
    BlendMode,
    /// A mask.
    Mask,
    /// A non-identity transform on a subtree.
    Transform,
    /// The item sits inside a clip or stacking context that is rasterised as a group.
    InsideRasterGroup,
    /// A clip to the glyphs of some text (`background-clip: text`).
    TextClip,
}

impl RasterReason {
    /// A number that tells the reasons apart, for a cache key.
    #[must_use]
    pub const fn tag(self) -> u8 {
        match self {
            Self::MultiStopGradient => 0,
            Self::RadialGradient => 1,
            Self::ConicGradient => 2,
            Self::RepeatingGradient => 3,
            Self::GradientInterpolationSpace => 4,
            Self::PerSideBorderColors => 5,
            Self::MixedBorderStyles => 6,
            Self::UnsupportedBorderStyle => 7,
            Self::EllipticalRadii => 8,
            Self::TextShadow => 9,
            Self::RoundedClip => 10,
            Self::PathClip => 11,
            Self::GroupOpacity => 12,
            Self::ImageOpacity => 13,
            Self::Filter => 14,
            Self::BackdropFilter => 15,
            Self::BlendMode => 16,
            Self::Mask => 17,
            Self::Transform => 18,
            Self::InsideRasterGroup => 19,
            Self::TextClip => 20,
        }
    }
}

/// What a stacking context holds, as far as opacity handling is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContextContent {
    /// Nothing paints inside the context.
    Empty,
    /// Exactly one primitive other than an image (quad, glyph run, path, ...) and no nested
    /// scope.
    SinglePrimitive,
    /// Exactly one image and no nested scope.
    SingleImage,
    /// Several primitives or a nested clip or stacking context.
    Multiple,
}

const fn raster(reason: RasterReason) -> Decision {
    Decision::Raster(reason)
}

fn first_raster(decisions: impl IntoIterator<Item = Decision>) -> Decision {
    decisions
        .into_iter()
        .find(|d| !d.is_native())
        .unwrap_or(Decision::Native)
}

fn radii_decision(radii: &CornerRadii) -> Decision {
    if radii.is_circular() {
        Decision::Native
    } else {
        raster(RasterReason::EllipticalRadii)
    }
}

fn linear_decision(g: &LinearGradient) -> Decision {
    if g.repeat == Repeat::Repeating {
        raster(RasterReason::RepeatingGradient)
    } else if g.stops.len() != 2 {
        raster(RasterReason::MultiStopGradient)
    } else if !matches!(g.space, ColorSpace::Srgb | ColorSpace::Oklab) {
        raster(RasterReason::GradientInterpolationSpace)
    } else {
        Decision::Native
    }
}

/// Classifies a fill. Wide-gamut solid colours count as native: the paint backend converts
/// them to sRGB, which the spike did not exercise.
#[must_use]
pub fn classify_fill(fill: &Fill) -> Decision {
    match fill {
        Fill::Solid(_) => Decision::Native,
        Fill::Linear(g) => linear_decision(g),
        Fill::Radial(g) if g.repeat == Repeat::Repeating => raster(RasterReason::RepeatingGradient),
        Fill::Radial(_) => raster(RasterReason::RadialGradient),
        Fill::Conic(g) if g.repeat == Repeat::Repeating => raster(RasterReason::RepeatingGradient),
        Fill::Conic(_) => raster(RasterReason::ConicGradient),
    }
}

/// Classifies a fill item. Like [`classify_fill`], except that a multi-stop linear gradient the
/// paint backend can split into two-stop quads ([`linear_pieces`]) is native.
#[must_use]
pub fn classify_fill_item(item: &FillItem) -> Decision {
    let own = match &item.fill {
        Fill::Linear(g) if linear_pieces(g, &item.shape).is_some() => Decision::Native,
        fill => classify_fill(fill),
    };
    first_raster([radii_decision(&item.shape.radii), own])
}

/// The narrowest dashed border GPUI's quad draws as Chrome does.
///
/// Its shader always draws dashes two widths long with one between; Chrome draws that only from
/// 3px, and three on, two off below (Blink's `DashLengthRatio` and `DashGapRatio`).
pub const NATIVE_DASH_MIN_WIDTH: f32 = 3.0;

/// Classifies a border: one colour and one style over the visible sides, solid, or dashed at
/// least [`NATIVE_DASH_MIN_WIDTH`] wide, circular radii.
#[must_use]
pub fn classify_border(border: &BorderItem) -> Decision {
    let style = border
        .visible_sides()
        .find(|s| match s.style {
            BorderStyle::Solid => false,
            BorderStyle::Dashed => s.width.get() < NATIVE_DASH_MIN_WIDTH,
            _ => true,
        })
        .map_or(Decision::Native, |_| {
            raster(RasterReason::UnsupportedBorderStyle)
        });
    let dashes = if border
        .visible_sides()
        .any(|s| s.style == BorderStyle::Dashed)
        && !gpui_dashes_match_chrome(border)
    {
        raster(RasterReason::UnsupportedBorderStyle)
    } else {
        Decision::Native
    };
    first_raster([
        radii_decision(&border.shape.radii),
        style,
        if border.has_uniform_style() {
            Decision::Native
        } else {
            raster(RasterReason::MixedBorderStyles)
        },
        dashes,
        if border.has_uniform_color() || trapezoids(border) {
            Decision::Native
        } else {
            raster(RasterReason::PerSideBorderColors)
        },
    ])
}

/// True when GPUI's quad draws as many dashes as Chrome along each dashed side (square
/// corners) or around the border (rounded). Both stretch the gaps to fit whole dashes, but GPUI
/// rounds the count down where Chrome takes the count whose gap is nearest the pattern's, and
/// it measures a rounded border on its outer edge where Chrome measures the centre line (see
/// [`super::dashes`]). With the same count the dashes fall in the same places.
fn gpui_dashes_match_chrome(border: &BorderItem) -> bool {
    let rect = border.shape.rect;
    let (w, h) = (rect.size.width.get(), rect.size.height.get());
    let chrome = |length: f32, width: f32, closed: bool| {
        dashes::dash_count(length, 2.0 * width, width, closed)
    };
    if border.shape.radii.is_zero() {
        // The shader dashes both horizontal sides for the wider of the two, and both vertical.
        let across = border.top.width.get().max(border.bottom.width.get());
        let down = border.left.width.get().max(border.right.width.get());
        return [
            (&border.top, w, across),
            (&border.bottom, w, across),
            (&border.left, h, down),
            (&border.right, h, down),
        ]
        .into_iter()
        .filter(|(side, ..)| side.is_visible())
        .all(|(side, length, dashed_for)| {
            let width = side.width.get();
            (width - dashed_for).abs() < f32::EPSILON
                && chrome(length, width, false).is_some()
                && chrome(length, width, false) == dashes::gpui_open_dash_count(length, width)
        });
    }
    // Around rounded corners, only a border of one width on every side is compared.
    let [top, ..] = border.sides();
    let width = top.width.get();
    let uniform = border
        .sides()
        .iter()
        .all(|s| s.is_visible() && (s.width.get() - width).abs() < f32::EPSILON);
    // The shader takes radii as they are, so radii that would be scaled down are left alone.
    let fits = |a: f32, b: f32, side: f32| a + b <= side;
    let r = border.shape.radii;
    let radii_fit = fits(r.top_left.x.get(), r.top_right.x.get(), w)
        && fits(r.bottom_left.x.get(), r.bottom_right.x.get(), w)
        && fits(r.top_left.y.get(), r.bottom_left.y.get(), h)
        && fits(r.top_right.y.get(), r.bottom_right.y.get(), h);
    if !(uniform && radii_fit) {
        return false;
    }
    let half = width / 2.0;
    let shrink = |radius: Radius| Radius {
        x: Px((radius.x.get() - half).max(0.0)),
        y: Px((radius.y.get() - half).max(0.0)),
    };
    let centre = RoundedRect::new(
        Rect::from_xywh(
            rect.origin.x.get() + half,
            rect.origin.y.get() + half,
            w - width,
            h - width,
        ),
        CornerRadii {
            top_left: shrink(r.top_left),
            top_right: shrink(r.top_right),
            bottom_right: shrink(r.bottom_right),
            bottom_left: shrink(r.bottom_left),
        },
    );
    let ours = chrome(dashes::outline_length(&centre), width, true);
    ours.is_some() && ours == dashes::gpui_closed_dash_count(&border.shape, width)
}

/// True when a border can be drawn as four trapezoids, one per side: square corners and every
/// visible side solid.
#[must_use]
pub fn trapezoids(border: &BorderItem) -> bool {
    border.shape.radii.is_zero()
        && border
            .visible_sides()
            .all(|s| s.style == BorderStyle::Solid)
}

/// Classifies box shadows: native for any number of layers, inset or outset.
#[must_use]
pub fn classify_box_shadow(shadow: &BoxShadowItem) -> Decision {
    radii_decision(&shadow.shape.radii)
}

/// Classifies a glyph run: native unless a text shadow is blurred. An unblurred shadow is the
/// same glyphs painted again at an offset in the shadow colour.
#[must_use]
pub fn classify_glyph_run(run: &GlyphRunItem) -> Decision {
    if run.shadows.iter().all(|shadow| shadow.blur.is_zero()) {
        Decision::Native
    } else {
        raster(RasterReason::TextShadow)
    }
}

/// Classifies an image: native unless its corner radii are elliptical.
#[must_use]
pub fn classify_image(image: &ImageItem) -> Decision {
    radii_decision(&image.radii)
}

/// Classifies a path by the fill or stroke paint it carries.
#[must_use]
pub fn classify_path_paint(paint: &PathPaint) -> Decision {
    match paint {
        PathPaint::Fill { fill, rule: _ } => classify_fill(fill),
        PathPaint::Stroke(stroke) => classify_fill(&stroke.fill),
    }
}

/// Classifies a clip region: only rectangles are native.
#[must_use]
pub fn classify_clip(shape: &ClipShape) -> Decision {
    match shape {
        ClipShape::Rect(_) => Decision::Native,
        ClipShape::Rounded(r) if r.radii.is_zero() => Decision::Native,
        ClipShape::Rounded(_) => raster(RasterReason::RoundedClip),
        ClipShape::Path(_) => raster(RasterReason::PathClip),
        ClipShape::Text(_) => raster(RasterReason::TextClip),
    }
}

/// Classifies a stacking context given what it holds.
///
/// Filters, backdrop filters, blend modes, masks, and non-identity transforms always need the
/// raster layer. Opacity below 1 is native only when at most one primitive is inside, because
/// GPUI fades each primitive on its own. An image cannot be faded at all.
#[must_use]
pub fn classify_stacking_context(
    ctx: &PushStackingContextItem,
    content: ContextContent,
) -> Decision {
    if !ctx.filters.is_empty() {
        raster(RasterReason::Filter)
    } else if !ctx.backdrop_filters.is_empty() {
        raster(RasterReason::BackdropFilter)
    } else if ctx.blend_mode != BlendMode::Normal {
        raster(RasterReason::BlendMode)
    } else if ctx.mask.is_some() {
        raster(RasterReason::Mask)
    } else if !ctx.transform.is_identity() {
        raster(RasterReason::Transform)
    } else if !ctx.opacity.is_opaque() && content == ContextContent::Multiple {
        raster(RasterReason::GroupOpacity)
    } else if !ctx.opacity.is_opaque() && content == ContextContent::SingleImage {
        raster(RasterReason::ImageOpacity)
    } else {
        Decision::Native
    }
}

/// Classifies one item on its own. A stacking context is judged as if it held several
/// items; use [`classify_list`] for the real content.
#[must_use]
pub fn classify_item(item: &DisplayItem) -> Decision {
    match item {
        DisplayItem::Fill(i) => classify_fill_item(i),
        DisplayItem::Border(i) => classify_border(i),
        DisplayItem::BoxShadow(i) => classify_box_shadow(i),
        DisplayItem::GlyphRun(i) => classify_glyph_run(i),
        DisplayItem::Image(i) => classify_image(i),
        DisplayItem::Path(i) => classify_path_paint(&i.paint),
        DisplayItem::PushClip(i) => classify_clip(&i.shape),
        DisplayItem::PushStackingContext(i) => {
            classify_stacking_context(i, ContextContent::Multiple)
        }
        // A native view: never rasterised (see `classify_list`).
        DisplayItem::PopClip(_) | DisplayItem::PopStackingContext(_) | DisplayItem::Slot(_) => {
            Decision::Native
        }
    }
}

/// What each open scope holds, gathered while walking the list.
#[derive(Clone, Copy)]
struct Open {
    push_index: usize,
    primitives: usize,
    images: usize,
    nested: bool,
}

/// The content of each stacking context, indexed like the items. Other slots are `None`.
fn context_contents(list: &DisplayList) -> Vec<Option<ContextContent>> {
    let mut contents = vec![None; list.items().len()];
    let mut open: Vec<Open> = Vec::new();
    for (index, item) in list.items().iter().enumerate() {
        match item {
            DisplayItem::PushClip(_) | DisplayItem::PushStackingContext(_) => {
                if let Some(parent) = open.last_mut() {
                    parent.nested = true;
                }
                open.push(Open {
                    push_index: index,
                    primitives: 0,
                    images: 0,
                    nested: false,
                });
            }
            DisplayItem::PopClip(_) | DisplayItem::PopStackingContext(_) => {
                if let Some(scope) = open.pop() {
                    let content = match (scope.nested, scope.primitives) {
                        (false, 0) => ContextContent::Empty,
                        (false, 1) if scope.images == 1 => ContextContent::SingleImage,
                        (false, 1) => ContextContent::SinglePrimitive,
                        (true | false, _) => ContextContent::Multiple,
                    };
                    if let Some(slot) = contents.get_mut(scope.push_index) {
                        *slot = Some(content);
                    }
                }
            }
            DisplayItem::Fill(_)
            | DisplayItem::Border(_)
            | DisplayItem::BoxShadow(_)
            | DisplayItem::GlyphRun(_)
            | DisplayItem::Image(_)
            | DisplayItem::Path(_) => {
                if let Some(scope) = open.last_mut() {
                    scope.primitives += 1;
                    if matches!(item, DisplayItem::Image(_)) {
                        scope.images += 1;
                    }
                }
            }
            // A view paints what the list cannot see, so its context is never a single
            // primitive that could be folded into one draw.
            DisplayItem::Slot(_) => {
                if let Some(scope) = open.last_mut() {
                    scope.nested = true;
                }
            }
        }
    }
    contents
}

/// For each stacking context that must be rasterised because a descendant reads what it has
/// painted so far, the reason.
///
/// A blend mode mixes with its backdrop, the content of the nearest enclosing stacking context
/// (CSS Compositing 1, 3.1: every stacking context is an isolated group). A backdrop filter
/// reads up to the nearest backdrop root (Filter Effects 2, 4: filter, opacity below 1, mask,
/// blend mode or backdrop filter). Rasterising only the descendant would give it a transparent
/// backdrop, so the raster part has to start at that ancestor. With no such ancestor the
/// backdrop is the page, and the descendant keeps its own decision.
fn backdrop_groups(list: &DisplayList) -> Vec<Option<RasterReason>> {
    let items = list.items();
    let mut groups = vec![None; items.len()];
    let mut open: Vec<(usize, bool)> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        match item {
            DisplayItem::PushStackingContext(ctx) => {
                let wanted = if !ctx.backdrop_filters.is_empty() {
                    open.iter()
                        .rev()
                        .find(|(_, root)| *root)
                        .map(|(at, _)| (*at, RasterReason::BackdropFilter))
                } else if ctx.blend_mode == BlendMode::Normal {
                    None
                } else {
                    open.last().map(|(at, _)| (*at, RasterReason::BlendMode))
                };
                if let Some((at, reason)) = wanted
                    && let Some(slot) = groups.get_mut(at)
                {
                    slot.get_or_insert(reason);
                }
                open.push((index, is_backdrop_root(ctx)));
            }
            DisplayItem::PopStackingContext(_) => {
                open.pop();
            }
            DisplayItem::Fill(_)
            | DisplayItem::Border(_)
            | DisplayItem::BoxShadow(_)
            | DisplayItem::GlyphRun(_)
            | DisplayItem::Image(_)
            | DisplayItem::Path(_)
            | DisplayItem::PushClip(_)
            | DisplayItem::PopClip(_)
            | DisplayItem::Slot(_) => {}
        }
    }
    groups
}

/// True when the context bounds what a backdrop filter inside it can read.
fn is_backdrop_root(ctx: &PushStackingContextItem) -> bool {
    !ctx.filters.is_empty()
        || !ctx.opacity.is_opaque()
        || ctx.mask.is_some()
        || ctx.blend_mode != BlendMode::Normal
        || !ctx.backdrop_filters.is_empty()
}

/// Classifies every item of a list, in order. A pop item gets the decision of its push, and
/// everything inside a raster scope gets [`RasterReason::InsideRasterGroup`].
///
/// A stacking context that holds a blending or backdrop-filtered descendant is rasterised
/// whole, so the descendant's backdrop is in the same raster.
#[must_use]
pub fn classify_list(list: &DisplayList) -> Vec<Decision> {
    let groups = backdrop_groups(list);
    let contents = context_contents(list);
    let mut scopes: Vec<Decision> = Vec::new();
    let mut raster_depth = 0_usize;
    let mut decisions = Vec::with_capacity(list.items().len());
    for (index, item) in list.items().iter().enumerate() {
        let inside = raster_depth > 0;
        let decision = match item {
            DisplayItem::PushStackingContext(ctx) => {
                let content = contents
                    .get(index)
                    .copied()
                    .flatten()
                    .unwrap_or(ContextContent::Multiple);
                let own = classify_stacking_context(ctx, content);
                let own = match groups.get(index).copied().flatten() {
                    Some(reason) if own.is_native() => raster(reason),
                    Some(_) | None => own,
                };
                open_scope(own, inside, &mut scopes, &mut raster_depth)
            }
            DisplayItem::PushClip(clip) => open_scope(
                classify_clip(&clip.shape),
                inside,
                &mut scopes,
                &mut raster_depth,
            ),
            DisplayItem::PopClip(_) | DisplayItem::PopStackingContext(_) => {
                let closed = scopes.pop().unwrap_or(Decision::Native);
                if !closed.is_native() {
                    raster_depth = raster_depth.saturating_sub(1);
                }
                closed
            }
            // A native view cannot be drawn into a raster: it paints natively, above the group
            // it sits in when that group is rasterised.
            DisplayItem::Slot(_) => Decision::Native,
            DisplayItem::Fill(_)
            | DisplayItem::Border(_)
            | DisplayItem::BoxShadow(_)
            | DisplayItem::GlyphRun(_)
            | DisplayItem::Image(_)
            | DisplayItem::Path(_) => {
                if inside {
                    raster(RasterReason::InsideRasterGroup)
                } else {
                    classify_item(item)
                }
            }
        };
        decisions.push(decision);
    }
    decisions
}

/// Records a pushed scope and returns the decision for its push item.
fn open_scope(
    own: Decision,
    inside_raster: bool,
    scopes: &mut Vec<Decision>,
    raster_depth: &mut usize,
) -> Decision {
    let recorded = if inside_raster {
        raster(RasterReason::InsideRasterGroup)
    } else {
        own
    };
    if !recorded.is_native() {
        *raster_depth += 1;
    }
    scopes.push(recorded);
    recorded
}

#[cfg(test)]
mod tests;
