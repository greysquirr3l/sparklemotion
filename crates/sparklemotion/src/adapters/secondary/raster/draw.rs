//! Walking one part of a display list onto a pixmap.
//!
//! Clips become coverage masks and stacking contexts become offscreen layers. Drawing inside a
//! layer starts with no mask: the clip in force where the context was pushed is applied once,
//! when the layer is composited back. Applying it to every draw inside as well would square the
//! coverage of its anti-aliased edge.

use tiny_skia::{
    FillRule as SkFillRule, LineCap as SkCap, LineJoin as SkJoin, Mask, Paint, Path as SkPath,
    Pixmap, PixmapPaint, Stroke as SkStroke, StrokeDash, Transform,
};

mod backdrop;
mod picture;
mod shadow;

use super::filter::{self, Similarity};
use super::project::Projection;
use super::{shader, shapes, text};
use crate::adapters::primary::paint::RasterOutput;
use crate::domain::border::{BorderItem, BorderStyle};
use crate::domain::classifier::NATIVE_DASH_MIN_WIDTH;
use crate::domain::clip::ClipShape;
use crate::domain::color::Rgba;
use crate::domain::dashes::{dash_gap, outline_length};
use crate::domain::fill::{Fill, FillItem};
use crate::domain::geometry::{CornerRadii, Point, Px, Radius, Rect, RoundedRect};
use crate::domain::item::DisplayItem;
use crate::domain::path::{FillRule, LineCap, LineJoin, PathItem, PathPaint};
use crate::domain::region::drawn_area;
use crate::domain::resources::{ImageData, ResourceTable};
use crate::domain::shadow::TextShadow;
use crate::domain::stacking::{
    BlendMode, Filter, Mask as CssMask, MaskMode, MaskSource, PushStackingContextItem,
    Transform as CssTransform,
};
use crate::domain::text::GlyphRunItem;

/// Rasterises `items` at `scale` device pixels per CSS pixel. `None` when the part holds
/// something not drawn here, paints nothing, or needs more than `max_pixels`.
pub(super) fn part(
    items: &[DisplayItem],
    resources: &ResourceTable,
    scale: f32,
    max_pixels: u64,
) -> Option<RasterOutput> {
    if !(scale.is_finite() && scale > 0.0 && items.iter().all(supported)) {
        return None;
    }
    let area = drawn_area(items)?;
    // The raster covers whole device pixels, so GPUI places it 1:1.
    let left = (area.origin.x.get() * scale).floor();
    let top = (area.origin.y.get() * scale).floor();
    let right = (area.right().get() * scale).ceil();
    let bottom = (area.bottom().get() * scale).ceil();
    let (width, height) = (device(right - left)?, device(bottom - top)?);
    if u64::from(width) * u64::from(height) > max_pixels {
        return None;
    }
    let base = Transform::from_scale(scale, scale).post_translate(-left, -top);
    let mut canvas = Canvas::new(width, height, base, resources)?;
    let isolated = blend_groups(items);
    for (index, item) in items.iter().enumerate() {
        canvas.item(item, isolated.get(index).copied().unwrap_or(false));
    }
    if canvas.refused {
        return None;
    }
    let pixmap = canvas.finish()?;
    let image = ImageData::rgba8(width, height, pixmap.take_demultiplied().into()).ok()?;
    let rect = Rect::from_xywh(
        left / scale,
        top / scale,
        (right - left) / scale,
        (bottom - top) / scale,
    );
    Some(RasterOutput { image, rect })
}

/// A whole, positive number of device pixels.
fn device(span: f32) -> Option<u32> {
    if !(span.is_finite() && (1.0..=65_536.0).contains(&span)) {
        return None;
    }
    // Checked above: a whole number from 1 to 65536 converts exactly.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "range checked just above"
    )]
    Some(span as u32)
}

/// False for an item this rasteriser cannot draw faithfully whatever surrounds it. Cases that
/// depend on the walk (a colour font, a backdrop outside the part) set `Canvas::refused`.
const fn supported(item: &DisplayItem) -> bool {
    match item {
        DisplayItem::Fill(_)
        | DisplayItem::Border(_)
        | DisplayItem::BoxShadow(_)
        | DisplayItem::Image(_)
        | DisplayItem::Path(_)
        | DisplayItem::GlyphRun(_)
        | DisplayItem::PushClip(_)
        | DisplayItem::PopClip(_)
        | DisplayItem::PopStackingContext(_)
        // A view is not drawn here: the painter paints it natively, above the raster.
        | DisplayItem::Slot(_) => true,
        DisplayItem::PushStackingContext(context) => {
            // The element's own filter would also filter the backdrop drawn into its layer.
            context.filters.is_empty() || context.backdrop_filters.is_empty()
        }
    }
}

/// For each item, true when it is a stacking context that a child blends into. Such a context
/// gets a layer of its own even when nothing else needs one, so the blend sees the group's
/// content and nothing painted outside it (CSS Compositing 1, 3.1).
fn blend_groups(items: &[DisplayItem]) -> Vec<bool> {
    let mut groups = vec![false; items.len()];
    let mut open: Vec<usize> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        match item {
            DisplayItem::PushStackingContext(context) => {
                if context.blend_mode != BlendMode::Normal
                    && let Some(parent) = open.last()
                    && let Some(slot) = groups.get_mut(*parent)
                {
                    *slot = true;
                }
                open.push(index);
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

/// CSS blend modes are the W3C compositing formulas tiny-skia implements under the same names.
const fn blend(mode: BlendMode) -> tiny_skia::BlendMode {
    use tiny_skia::BlendMode as Sk;
    match mode {
        BlendMode::Normal => Sk::SourceOver,
        BlendMode::Multiply => Sk::Multiply,
        BlendMode::Screen => Sk::Screen,
        BlendMode::Overlay => Sk::Overlay,
        BlendMode::Darken => Sk::Darken,
        BlendMode::Lighten => Sk::Lighten,
        BlendMode::ColorDodge => Sk::ColorDodge,
        BlendMode::ColorBurn => Sk::ColorBurn,
        BlendMode::HardLight => Sk::HardLight,
        BlendMode::SoftLight => Sk::SoftLight,
        BlendMode::Difference => Sk::Difference,
        BlendMode::Exclusion => Sk::Exclusion,
        BlendMode::Hue => Sk::Hue,
        BlendMode::Saturation => Sk::Saturation,
        BlendMode::Color => Sk::Color,
        BlendMode::Luminosity => Sk::Luminosity,
    }
}

/// The device pixels `rect` covers through `transform`, cut to a `width` by `height` layer;
/// `None` when nothing of it is inside.
fn device_area(
    rect: Rect,
    transform: Transform,
    width: u32,
    height: u32,
) -> Option<backdrop::Area> {
    let (x, y) = (rect.origin.x.0, rect.origin.y.0);
    let (right, bottom) = (x + rect.size.width.0, y + rect.size.height.0);
    let mut corners = [
        tiny_skia::Point::from_xy(x, y),
        tiny_skia::Point::from_xy(right, y),
        tiny_skia::Point::from_xy(right, bottom),
        tiny_skia::Point::from_xy(x, bottom),
    ];
    transform.map_points(&mut corners);
    let fold = |pick: fn(f32, f32) -> f32, axis: fn(&tiny_skia::Point) -> f32| {
        corners.iter().map(axis).reduce(pick)
    };
    #[expect(
        clippy::cast_precision_loss,
        reason = "layers are far below 2^24 pixels"
    )]
    let (w, h) = (width as f32, height as f32);
    let x0 = fold(f32::min, |p| p.x)?.floor().clamp(0.0, w);
    let y0 = fold(f32::min, |p| p.y)?.floor().clamp(0.0, h);
    let x1 = fold(f32::max, |p| p.x)?.ceil().clamp(0.0, w);
    let y1 = fold(f32::max, |p| p.y)?.ceil().clamp(0.0, h);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to the layer, so non-negative whole numbers below 2^24"
    )]
    Some(backdrop::Area {
        x: x0 as u32,
        y: y0 as u32,
        width: (x1 - x0) as u32,
        height: (y1 - y0) as u32,
    })
}

/// True when the context bounds what a backdrop filter inside it reads (Filter Effects 2, 4).
fn is_backdrop_root(context: &PushStackingContextItem) -> bool {
    !context.filters.is_empty()
        || !context.opacity.is_opaque()
        || context.mask.is_some()
        || context.blend_mode != BlendMode::Normal
        || !context.backdrop_filters.is_empty()
}

/// What a pop restores.
enum Scope {
    Clip {
        mask: Option<Mask>,
    },
    Context {
        mask: Option<Mask>,
        transform: Transform,
        /// `None` when the context draws straight into its parent.
        layer: Option<Box<Layer>>,
        /// True for a backdrop root, which bounds what a backdrop filter inside it reads.
        backdrop_root: bool,
    },
}

/// What happens to a context's offscreen layer when it is composited back: its filters run
/// first, then its mask, then its opacity (Filter Effects 1, 3: filter, clipping, masking,
/// opacity).
struct Layer {
    opacity: f32,
    blend: BlendMode,
    filters: Vec<Filter>,
    /// How the filters' coordinate space maps to device pixels.
    space: Similarity,
    /// The `mask-image` coverage, in the layer's pixels.
    mask: Option<Mask>,
    /// Set for a transform with perspective: the layer holds the content flat, and is
    /// resampled into the device after its filters and mask.
    projection: Option<Projection>,
}

struct Canvas<'a> {
    resources: &'a ResourceTable,
    /// The target and every open layer; drawing goes to the last.
    layers: Vec<Pixmap>,
    mask: Option<Mask>,
    transform: Transform,
    scopes: Vec<Scope>,
    /// Set when the walk met something it cannot draw faithfully, such as a filter under a
    /// skew. The whole part is then refused.
    refused: bool,
}

impl<'a> Canvas<'a> {
    fn new(
        width: u32,
        height: u32,
        transform: Transform,
        resources: &'a ResourceTable,
    ) -> Option<Self> {
        Some(Self {
            resources,
            layers: vec![Pixmap::new(width, height)?],
            mask: None,
            transform,
            scopes: Vec::new(),
            refused: false,
        })
    }

    fn finish(mut self) -> Option<Pixmap> {
        // A list from `DisplayList::new` is balanced; anything left open is closed in order.
        while !self.scopes.is_empty() {
            self.pop();
        }
        self.layers.pop()
    }

    fn target(&mut self) -> Option<&mut Pixmap> {
        self.layers.last_mut()
    }

    /// Draws one item. `isolated` marks a context that a child blends into.
    fn item(&mut self, item: &DisplayItem, isolated: bool) {
        match item {
            DisplayItem::Fill(fill) => self.fill(fill),
            DisplayItem::Border(border) => self.border(border),
            DisplayItem::Path(path) => self.path(path),
            DisplayItem::PushClip(clip) => self.push_clip(&clip.shape),
            DisplayItem::PushStackingContext(context) => self.push_context(context, isolated),
            DisplayItem::PopClip(_) | DisplayItem::PopStackingContext(_) => self.pop(),
            DisplayItem::GlyphRun(run) => self.glyph_run(run),
            DisplayItem::BoxShadow(shadow) => self.box_shadow(shadow),
            DisplayItem::Image(image) => self.image(image),
            // Painted natively by the painter, above this raster.
            DisplayItem::Slot(_) => {}
        }
    }

    /// A glyph run in CSS order: shadows (the first listed on top), underlines and overlines,
    /// the glyphs, then line-throughs. Shadows copy the decorations too (CSS Text Decoration 3,
    /// 4).
    fn glyph_run(&mut self, run: &GlyphRunItem) {
        let Some(paths) = text::paths(run, self.resources) else {
            self.refused = true;
            return;
        };
        for shadow in run.shadows.iter().rev() {
            self.text_shadow(&paths, shadow);
        }
        self.run_paths(&paths, None, run.color);
    }

    /// Draws a run's paths; `tint` replaces every colour, for a shadow.
    fn run_paths(&mut self, paths: &text::RunPaths, tint: Option<Rgba>, color: Rgba) {
        let area = Rect::default();
        for d in &paths.under {
            self.decoration(d, tint);
        }
        if let Some(glyphs) = &paths.glyphs {
            let fill = Fill::Solid(tint.unwrap_or(color));
            self.paint_path(glyphs, &fill, area, SkFillRule::Winding);
            if let Some(width) = paths.bold {
                let line = SkStroke {
                    width,
                    line_join: SkJoin::Round,
                    ..SkStroke::default()
                };
                self.stroke(glyphs, &fill, area, &line);
            }
        }
        for d in &paths.through {
            self.decoration(d, tint);
        }
    }

    fn decoration(&mut self, d: &text::Decoration, tint: Option<Rgba>) {
        let fill = Fill::Solid(tint.unwrap_or(d.color));
        match &d.stroke {
            Some(line) => self.stroke(&d.path, &fill, Rect::default(), line),
            None => self.paint_path(&d.path, &fill, Rect::default(), SkFillRule::Winding),
        }
    }

    /// One `text-shadow`: the run's paths moved and tinted, blurred with a deviation of half
    /// the blur radius (CSS Text Decoration 3, 4, as for `box-shadow`).
    fn text_shadow(&mut self, paths: &text::RunPaths, shadow: &TextShadow) {
        let saved = self.transform;
        self.transform = saved.pre_translate(shadow.offset_x.get(), shadow.offset_y.get());
        if shadow.blur.get() <= 0.0 {
            self.run_paths(paths, Some(shadow.color), shadow.color);
            self.transform = saved;
            return;
        }
        let Some(space) = Similarity::of(saved) else {
            self.refused = true;
            self.transform = saved;
            return;
        };
        let (width, height) = self
            .layers
            .last()
            .map_or((0, 0), |p| (p.width(), p.height()));
        let Some(layer) = Pixmap::new(width, height) else {
            self.refused = true;
            self.transform = saved;
            return;
        };
        self.layers.push(layer);
        let clip = self.mask.take();
        self.run_paths(paths, Some(shadow.color), shadow.color);
        self.transform = saved;
        self.mask = clip;
        let Some(mut layer) = self.layers.pop() else {
            return;
        };
        filter::blur(&mut layer, shadow.blur.get() / 2.0 * space.scale);
        let mask = self.mask.take();
        if let Some(target) = self.target() {
            target.draw_pixmap(
                0,
                0,
                layer.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                mask.as_ref(),
            );
        }
        self.mask = mask;
    }

    fn stroke(&mut self, path: &SkPath, fill: &Fill, area: Rect, line: &SkStroke) {
        let Some(shader) = shader::shader(fill, area) else {
            return;
        };
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        let (transform, mask) = (self.transform, self.mask.take());
        if let Some(target) = self.target() {
            target.stroke_path(path, &paint, line, transform, mask.as_ref());
        }
        self.mask = mask;
    }

    fn paint_path(&mut self, path: &SkPath, fill: &Fill, area: Rect, rule: SkFillRule) {
        if let Some(shader) = shader::shader(fill, area) {
            self.fill_shader(path, shader, rule);
        }
    }

    /// Fills `path` with `shader` under the current transform and clip.
    fn fill_shader(&mut self, path: &SkPath, shader: tiny_skia::Shader<'_>, rule: SkFillRule) {
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        let (transform, mask) = (self.transform, self.mask.take());
        if let Some(target) = self.target() {
            target.fill_path(path, &paint, rule, transform, mask.as_ref());
        }
        self.mask = mask;
    }

    fn fill(&mut self, fill: &FillItem) {
        if let Some(path) = shapes::rounded_rect(&fill.shape) {
            self.paint_path(&path, &fill.fill, fill.shape.rect, SkFillRule::Winding);
        }
    }

    /// A border: one ring when every visible side is solid and one colour, otherwise each
    /// visible side in its mitred part of the ring, drawn in its own style.
    fn border(&mut self, border: &BorderItem) {
        let rect = border.shape.rect;
        let (w, h) = (rect.size.width.get(), rect.size.height.get());
        let outer = RoundedRect::new(rect, shapes::fitted(border.shape.radii, w, h));
        let sides = border.sides();
        let widths = sides.map(|side| {
            if side.is_visible() {
                side.width.get()
            } else {
                0.0
            }
        });
        let [top, right, bottom, left] = widths;
        let Some(ring) = ring(&outer, top, right, bottom, left) else {
            return;
        };
        let all_solid = border
            .visible_sides()
            .all(|side| side.style == BorderStyle::Solid);
        if all_solid && border.has_uniform_color() {
            if let Some(first) = border.visible_sides().next() {
                self.paint_path(&ring, &Fill::Solid(first.color), rect, SkFillRule::EvenOdd);
            }
            return;
        }
        let Some(target) = self.layers.last() else {
            return;
        };
        let Some(mut cut) = self
            .mask
            .clone()
            .or_else(|| full_mask(target.width(), target.height()))
        else {
            return;
        };
        cut.intersect_path(&ring, SkFillRule::EvenOdd, true, self.transform);
        let outer_mask = self.mask.replace(cut.clone());
        if let [first, ..] = sides
            && is_one_opaque_pattern(&sides)
        {
            // Every side draws the same dots or dashes, so the ring alone cuts them: splitting
            // the ring into antialiased side regions would leave faint seams on the mitres.
            if outer.radii.is_zero() {
                for (index, side) in sides.into_iter().enumerate() {
                    self.patterned_line(side, index, rect);
                }
            } else {
                self.patterned_ring(first, &outer, widths);
            }
            self.mask = outer_mask;
            return;
        }
        for (index, (side, region)) in sides
            .into_iter()
            .zip(side_regions(&outer, widths))
            .enumerate()
        {
            if !side.is_visible() {
                continue;
            }
            let Some(region) = shapes::polygon(&region) else {
                continue;
            };
            let mut here = cut.clone();
            here.intersect_path(&region, SkFillRule::Winding, true, self.transform);
            self.mask = Some(here);
            // Top and left are the sides a light from the top left falls on.
            let lit = index == 0 || index == 3;
            self.border_side(side, index, lit, (&outer, widths), &ring);
        }
        self.mask = outer_mask;
    }

    /// One side of a border, drawn into the current mask (the side's part of the ring).
    /// `index` is the side's place in top, right, bottom, left order.
    fn border_side(
        &mut self,
        side: &crate::domain::border::BorderSide,
        index: usize,
        lit: bool,
        (outer, widths): (&RoundedRect, [f32; 4]),
        ring: &SkPath,
    ) {
        let rect = outer.rect;
        let fill_ring = |canvas: &mut Self, path: &SkPath, color: Rgba| {
            canvas.paint_path(path, &Fill::Solid(color), rect, SkFillRule::EvenOdd);
        };
        let part = |from: f32, to: f32| {
            ring_between(
                &inset(outer, widths.map(|w| w * from)),
                &inset(outer, widths.map(|w| w * to)),
            )
        };
        let (dark, light) = (
            shaded(side.color, Shade::Dark),
            shaded(side.color, Shade::Light),
        );
        match side.style {
            BorderStyle::Double => {
                // Two lines of a third of the width each, with a third between them.
                for band in [part(0.0, 1.0 / 3.0), part(2.0 / 3.0, 1.0)]
                    .into_iter()
                    .flatten()
                {
                    fill_ring(self, &band, side.color);
                }
            }
            BorderStyle::Groove | BorderStyle::Ridge => {
                // The outer half shaded one way and the inner half the other: a groove is dark
                // outside on the lit sides, a ridge light.
                let outer_dark = (side.style == BorderStyle::Groove) == lit;
                let (outside, inside) = if outer_dark {
                    (dark, light)
                } else {
                    (light, dark)
                };
                if let Some(band) = part(0.0, 0.5) {
                    fill_ring(self, &band, outside);
                }
                if let Some(band) = part(0.5, 1.0) {
                    fill_ring(self, &band, inside);
                }
            }
            BorderStyle::Inset | BorderStyle::Outset => {
                let is_dark = (side.style == BorderStyle::Inset) == lit;
                fill_ring(self, ring, if is_dark { dark } else { light });
            }
            BorderStyle::Dotted | BorderStyle::Dashed if outer.radii.is_zero() => {
                self.patterned_line(side, index, outer.rect);
            }
            BorderStyle::Dotted | BorderStyle::Dashed => {
                self.patterned_ring(side, outer, widths);
            }
            BorderStyle::Solid | BorderStyle::None | BorderStyle::Hidden => {
                fill_ring(self, ring, side.color);
            }
        }
    }

    /// A dotted or dashed side of a border with square corners, as Chrome lays it out: the
    /// side's centre line from corner to corner, dashes of a fixed length with the gaps
    /// stretched or squeezed so the line starts and ends with a dash or dot (see [`dash_gap`]),
    /// or square dots as [`Self::square_dots`] lays them out.
    /// The current mask cuts the end dashes at the corners, where the neighbouring side's end
    /// dash fills the rest.
    fn patterned_line(
        &mut self,
        side: &crate::domain::border::BorderSide,
        index: usize,
        rect: Rect,
    ) {
        let width = side.width.get();
        let half = width / 2.0;
        let (left, top) = (rect.origin.x.get(), rect.origin.y.get());
        let (right, bottom) = (rect.right().get(), rect.bottom().get());
        let ((x0, y0), (x1, y1)) = match index {
            0 => ((left, top + half), (right, top + half)),
            1 => ((right - half, top), (right - half, bottom)),
            2 => ((left, bottom - half), (right, bottom - half)),
            _ => ((left + half, top), (left + half, bottom)),
        };
        let length = (x1 - x0) + (y1 - y0);
        let pattern = Pattern::of(side.style, width);
        if side.style == BorderStyle::Dotted && !pattern.round && length >= 3.0 * width {
            self.square_dots(side, ((x0, y0), (x1, y1)), length, rect);
            return;
        }
        // A round dot's cap reaches half a width past its centre, so Blink moves the ends in
        // to keep the end dots inside the corners.
        let inset = if pattern.round { half } else { 0.0 };
        let (dx, dy) = if index.is_multiple_of(2) {
            (inset, 0.0)
        } else {
            (0.0, inset)
        };
        let mut builder = tiny_skia::PathBuilder::new();
        builder.move_to(x0 + dx, y0 + dy);
        builder.line_to(x1 - dx, y1 - dy);
        let Some(line) = builder.finish() else {
            return;
        };
        self.stroke_pattern(
            &line,
            side,
            pattern.stroke(length, false),
            rect,
            side.width.get(),
        );
    }

    /// Square dots along a side from `from` to `to`, as Chrome draws dots up to 3px: a dot at
    /// each end, the dots between one width apart counted back from the far end, and whatever
    /// length is left over as a longer gap after the first dot. Unlike dashes, the gaps are not
    /// stretched, so every dot stays on whole pixels. Measured from Chrome's output, since Blink's
    /// source is not available here.
    fn square_dots(
        &mut self,
        side: &crate::domain::border::BorderSide,
        (from, to): ((f32, f32), (f32, f32)),
        length: f32,
        rect: Rect,
    ) {
        let width = side.width.get();
        let leftover = 2.0f32.mul_add(-width, length) % (2.0 * width);
        let (ux, uy) = ((to.0 - from.0) / length, (to.1 - from.1) / length);
        let at = |t: f32| (ux.mul_add(t, from.0), uy.mul_add(t, from.1));
        let mut builder = tiny_skia::PathBuilder::new();
        // Each piece starts the dash pattern afresh, so the first is one whole dot and the
        // second runs dot, gap, dot... to the far end.
        let (first_end, second_start) = (at(width), at(width + leftover));
        builder.move_to(from.0, from.1);
        builder.line_to(first_end.0, first_end.1);
        builder.move_to(second_start.0, second_start.1);
        builder.line_to(to.0, to.1);
        let Some(line) = builder.finish() else {
            return;
        };
        let stroke = SkStroke {
            dash: StrokeDash::new(vec![width, width], 0.0),
            ..SkStroke::default()
        };
        self.stroke_pattern(&line, side, stroke, rect, side.width.get());
    }

    /// A dotted or dashed side of a border with rounded corners, as Chrome draws it: the whole
    /// border's rounded centre line, from the end of the top-left corner clockwise, with the
    /// gaps fitted to the closed line, cut to this side by the current mask.
    fn patterned_ring(
        &mut self,
        side: &crate::domain::border::BorderSide,
        outer: &RoundedRect,
        widths: [f32; 4],
    ) {
        // Chrome's centre line for a curved border is the border box moved in by whole
        // pixels (the outsets it insets by hold integers), so the corners of a border an odd
        // number of pixels wide are half a pixel wider than the middle of the border, and its
        // dashes fall where Chrome's do.
        let centre = inset(outer, widths.map(|w| (w / 2.0).floor()));
        let Some(line) = shapes::rounded_rect(&centre) else {
            return;
        };
        let pattern = Pattern::of(side.style, side.width.get());
        let fitted = RoundedRect::new(
            centre.rect,
            shapes::fitted(
                centre.radii,
                centre.rect.size.width.get(),
                centre.rect.size.height.get(),
            ),
        );
        let stroke = pattern.stroke(outline_length(&fitted), true);
        self.stroke_pattern(
            &line,
            side,
            stroke,
            outer.rect,
            pattern.pen(side.width.get()),
        );
    }

    /// Strokes `line` in the side's colour with `stroke`'s caps and dashes and a pen
    /// `width` wide, inside the current mask.
    fn stroke_pattern(
        &mut self,
        line: &SkPath,
        side: &crate::domain::border::BorderSide,
        stroke: SkStroke,
        area: Rect,
        width: f32,
    ) {
        let Some(shader) = shader::shader(&Fill::Solid(side.color), area) else {
            return;
        };
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        let stroke = SkStroke { width, ..stroke };
        let (transform, mask) = (self.transform, self.mask.take());
        if let Some(target) = self.target() {
            target.stroke_path(line, &paint, &stroke, transform, mask.as_ref());
        }
        self.mask = mask;
    }

    fn path(&mut self, item: &PathItem) {
        let Some(path) = shapes::path(&item.path) else {
            return;
        };
        let area = item.path.bounds().unwrap_or_default();
        match &item.paint {
            PathPaint::Fill { fill, rule } => {
                let rule = match rule {
                    FillRule::NonZero => SkFillRule::Winding,
                    FillRule::EvenOdd => SkFillRule::EvenOdd,
                };
                self.paint_path(&path, fill, area, rule);
            }
            PathPaint::Stroke(stroke) => {
                let Some(shader) = shader::shader(&stroke.fill, area) else {
                    return;
                };
                let paint = Paint {
                    shader,
                    anti_alias: true,
                    ..Paint::default()
                };
                let dashes: Vec<f32> = stroke.dashes.iter().map(|d| d.get()).collect();
                let line = SkStroke {
                    width: stroke.width.get(),
                    line_cap: match stroke.cap {
                        LineCap::Butt => SkCap::Butt,
                        LineCap::Round => SkCap::Round,
                        LineCap::Square => SkCap::Square,
                    },
                    line_join: match stroke.join {
                        LineJoin::Miter => SkJoin::Miter,
                        LineJoin::Round => SkJoin::Round,
                        LineJoin::Bevel => SkJoin::Bevel,
                    },
                    dash: StrokeDash::new(dashes, 0.0),
                    ..SkStroke::default()
                };
                let (transform, mask) = (self.transform, self.mask.take());
                if let Some(target) = self.target() {
                    target.stroke_path(&path, &paint, &line, transform, mask.as_ref());
                }
                self.mask = mask;
            }
        }
    }

    fn push_clip(&mut self, shape: &ClipShape) {
        let saved = self.mask.clone();
        let path = match shape {
            ClipShape::Rect(rect) => shapes::rect(*rect),
            ClipShape::Rounded(rounded) => shapes::rounded_rect(rounded),
            ClipShape::Path(path) => shapes::path(path),
            ClipShape::Text(clip) => self.glyph_outlines(clip),
        };
        let (width, height) = self
            .layers
            .last()
            .map_or((0, 0), |p| (p.width(), p.height()));
        let next = match (path, self.mask.take()) {
            // A clip with no area hides everything inside it.
            (None, _) => Mask::new(width, height),
            (Some(path), Some(mut mask)) => {
                mask.intersect_path(&path, SkFillRule::Winding, true, self.transform);
                Some(mask)
            }
            (Some(path), None) => Mask::new(width, height).map(|mut mask| {
                mask.fill_path(&path, SkFillRule::Winding, true, self.transform);
                mask
            }),
        };
        self.mask = next;
        self.scopes.push(Scope::Clip { mask: saved });
    }

    /// The glyph outlines of a text clip, as one path, cut to its bounds by the background it
    /// clips. A run whose outlines cannot be read (a colour font, a missing face) refuses the
    /// part, as drawing the run would. `None`, a clip with no area, when every run is blank.
    fn glyph_outlines(&mut self, clip: &crate::domain::clip::TextClip) -> Option<tiny_skia::Path> {
        let mut builder = tiny_skia::PathBuilder::new();
        for run in clip.runs.iter() {
            let Some(paths) = text::paths(run, self.resources) else {
                self.refused = true;
                return None;
            };
            if let Some(glyphs) = paths.glyphs {
                builder.push_path(&glyphs);
            }
        }
        builder.finish()
    }

    fn push_context(&mut self, context: &PushStackingContextItem, isolated: bool) {
        let outer = self.transform;
        let canvas = self
            .layers
            .last()
            .map_or((0, 0), |p| (p.width(), p.height()));
        let (local, projection) = match context.transform {
            CssTransform::Identity => (None, None),
            CssTransform::Affine(t) => (Some(t), None),
            CssTransform::Matrix(m) => {
                if let Some(t) = m.as_affine() {
                    (Some(t), None)
                } else {
                    let projection = Projection::new(&m, outer, context.bounds, canvas);
                    if projection.is_none() {
                        // Behind the viewer, singular, or too large to draw flat.
                        self.refused = true;
                    }
                    (None, projection)
                }
            }
        };
        // CSS transforms are in document space, applied before the device mapping. The
        // context's filters and mask run in the space its own transform maps from; under
        // perspective that space is the flat layer.
        let inner = projection.as_ref().map_or_else(
            || {
                local.map_or(outer, |t| {
                    outer.pre_concat(Transform::from_row(t.a, t.b, t.c, t.d, t.e, t.f))
                })
            },
            Projection::flat,
        );
        let reads_backdrop =
            context.blend_mode != BlendMode::Normal || !context.backdrop_filters.is_empty();
        if reads_backdrop && !self.has_backdrop(context) {
            // The backdrop lies outside this part, so this raster cannot show it.
            self.refused = true;
        }
        if projection.is_some() && !context.backdrop_filters.is_empty() {
            // The backdrop is in device space and the flat layer is not.
            self.refused = true;
        }
        let plain = context.opacity.is_opaque()
            && context.filters.is_empty()
            && context.mask.is_none()
            && !reads_backdrop
            && !isolated
            && projection.is_none();
        let layer = if plain {
            None
        } else {
            let (width, height) = projection.as_ref().map_or(canvas, |p| (p.width, p.height));
            let space = if context.filters.is_empty() {
                Similarity::of(Transform::identity())
            } else {
                Similarity::of(inner)
            };
            // The mask belongs to the element, so it moves with the element's transform.
            // Outer `None`: the mask could not be built. Inner `None`: there is no mask.
            let mask = context.mask.as_ref().map_or(Some(None), |css| {
                self.css_mask(css, inner, width, height).map(Some)
            });
            let pixmap = self.backdrop_layer(context, inner, width, height);
            if let (Some(space), Some(mask), Some(pixmap)) = (space, mask, pixmap) {
                self.layers.push(pixmap);
                Some(Box::new(Layer {
                    opacity: context.opacity.get(),
                    blend: context.blend_mode,
                    filters: context.filters.clone(),
                    space,
                    mask,
                    projection,
                }))
            } else {
                self.refused = true;
                None
            }
        };
        let mask = if layer.is_some() {
            self.mask.take()
        } else {
            self.mask.clone()
        };
        self.scopes.push(Scope::Context {
            mask,
            transform: outer,
            layer,
            backdrop_root: is_backdrop_root(context),
        });
        self.transform = inner;
    }

    /// True when what `context` reads lies inside this part: an enclosing stacking context
    /// for a blend, an enclosing backdrop root for a backdrop filter.
    fn has_backdrop(&self, context: &PushStackingContextItem) -> bool {
        let mut enclosing = self.scopes.iter().filter_map(|scope| match scope {
            Scope::Context {
                backdrop_root,
                mask: _,
                transform: _,
                layer: _,
            } => Some(*backdrop_root),
            Scope::Clip { mask: _ } => None,
        });
        if context.backdrop_filters.is_empty() {
            enclosing.next().is_some()
        } else {
            enclosing.any(|root| root)
        }
    }

    /// A fresh layer for `context`. With a backdrop filter, it starts with what has been drawn
    /// behind the element, filtered and cut to its border box, so the element's content and
    /// its opacity and blending apply over it (Filter Effects 2, 3).
    fn backdrop_layer(
        &self,
        context: &PushStackingContextItem,
        inner: Transform,
        width: u32,
        height: u32,
    ) -> Option<Pixmap> {
        let mut layer = Pixmap::new(width, height)?;
        if context.backdrop_filters.is_empty() {
            return Some(layer);
        }
        let space = Similarity::of(inner)?;
        let source = self.layers.last()?;
        // Only what lies behind the border box is filtered, extended past its edge so a blur
        // neither pulls in its surroundings nor fades where the box ends.
        let Some(area) = device_area(context.border_box.rect, inner, width, height) else {
            return Some(layer);
        };
        let outset = crate::domain::region::filter_outset(&context.backdrop_filters);
        let reach = outset
            .left
            .max(outset.top)
            .max(outset.right)
            .max(outset.bottom);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the reach is finite, non-negative and clamped to the layer's size"
        )]
        let reach = (reach * space.scale).ceil().clamp(0.0, f32::from(u16::MAX)) as u32;
        let mut input = backdrop::padded(source, area, reach)?;
        filter::apply(&mut input, &context.backdrop_filters, space)?;
        let (left, top) = (
            i32::try_from(area.x).ok()? - i32::try_from(reach).ok()?,
            i32::try_from(area.y).ok()? - i32::try_from(reach).ok()?,
        );
        let mut region = Mask::new(width, height)?;
        region.fill_path(
            &shapes::rounded_rect(&context.border_box)?,
            SkFillRule::Winding,
            true,
            inner,
        );
        // Straight onto the empty layer, cut by the border box: drawing over transparent
        // pixels copies, so a placed copy first would only cost a layer and a pass.
        layer.draw_pixmap(
            left,
            top,
            input.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            Some(&region),
        );
        Some(layer)
    }

    fn pop(&mut self) {
        match self.scopes.pop() {
            Some(Scope::Clip { mask }) => self.mask = mask,
            Some(Scope::Context {
                mask,
                transform,
                layer,
                backdrop_root: _,
            }) => {
                self.transform = transform;
                self.mask = mask;
                if let Some(layer) = layer
                    && let Some(mut group) = self.layers.pop()
                {
                    if filter::apply(&mut group, &layer.filters, layer.space).is_none() {
                        self.refused = true;
                    }
                    let paint = PixmapPaint {
                        opacity: layer.opacity,
                        blend_mode: blend(layer.blend),
                        ..PixmapPaint::default()
                    };
                    let combined = if let Some(projection) = &layer.projection {
                        // The mask is in the flat layer's space, the clip in the device's.
                        if let Some(own) = &layer.mask {
                            apply_mask(&mut group, own);
                        }
                        let canvas = self
                            .layers
                            .last()
                            .map_or((0, 0), |p| (p.width(), p.height()));
                        match projection.resample(&group, canvas) {
                            Some(device) => group = device,
                            None => self.refused = true,
                        }
                        self.mask.clone()
                    } else {
                        match (layer.mask, &self.mask) {
                            (Some(mut own), Some(clip)) => {
                                multiply(&mut own, clip);
                                Some(own)
                            }
                            (Some(own), None) => Some(own),
                            (None, clip) => clip.clone(),
                        }
                    };
                    if let Some(target) = self.target() {
                        target.draw_pixmap(
                            0,
                            0,
                            group.as_ref(),
                            &paint,
                            Transform::identity(),
                            combined.as_ref(),
                        );
                    }
                }
            }
            None => {}
        }
    }

    /// The coverage of a `mask-image` layer over the device canvas: the source painted into
    /// the mask's area, nothing outside it (`mask-clip: border-box`).
    ///
    /// An image that is missing or does not decode is a transparent black layer (CSS Masking
    /// 1, 6.1), which hides the element; it is not the same as no mask.
    fn css_mask(
        &self,
        css: &CssMask,
        transform: Transform,
        width: u32,
        height: u32,
    ) -> Option<Mask> {
        let mut coverage = Pixmap::new(width, height)?;
        let area = css.rect;
        let rect = tiny_skia::Rect::from_xywh(
            area.origin.x.get(),
            area.origin.y.get(),
            area.size.width.get(),
            area.size.height.get(),
        );
        let picture = match &css.source {
            MaskSource::Image(id) => self.resources.image(*id).and_then(super::image::pixmap),
            MaskSource::Gradient(_) => None,
        };
        let shader = match &css.source {
            MaskSource::Gradient(fill) => shader::shader(fill, area),
            MaskSource::Image(_) => picture.as_ref().and_then(|p| stretched(p, area)),
        };
        if let (Some(rect), Some(shader)) = (rect, shader) {
            let paint = Paint {
                shader,
                anti_alias: true,
                ..Paint::default()
            };
            coverage.fill_rect(rect, &paint, transform, None);
        }
        let kind = match css.mode {
            MaskMode::Alpha => tiny_skia::MaskType::Alpha,
            MaskMode::Luminance => tiny_skia::MaskType::Luminance,
        };
        Some(Mask::from_pixmap(coverage.as_ref(), kind))
    }
}

/// A shader that stretches `picture` over `area`.
fn stretched(picture: &Pixmap, area: Rect) -> Option<tiny_skia::Shader<'_>> {
    let (w, h) = (f32_of(picture.width())?, f32_of(picture.height())?);
    let fit = Transform::from_row(
        area.size.width.get() / w,
        0.0,
        0.0,
        area.size.height.get() / h,
        area.origin.x.get(),
        area.origin.y.get(),
    );
    Some(tiny_skia::Pattern::new(
        picture.as_ref(),
        tiny_skia::SpreadMode::Pad,
        tiny_skia::FilterQuality::Bilinear,
        1.0,
        fit,
    ))
}

/// An image side as a float, exact. `None` past 65535 pixels, which no mask needs.
fn f32_of(side: u32) -> Option<f32> {
    u16::try_from(side).ok().map(f32::from)
}

/// `pixmap` faded by `mask`, pixel by pixel; premultiplied, so every channel scales.
fn apply_mask(pixmap: &mut Pixmap, mask: &Mask) {
    let pixels = pixmap.data_mut().as_chunks_mut::<4>().0;
    for (px, coverage) in pixels.iter_mut().zip(mask.data()) {
        let coverage = u16::from(*coverage);
        *px = px.map(|c| {
            let scaled = (u16::from(c) * coverage + 127) / 255;
            u8::try_from(scaled).unwrap_or(u8::MAX)
        });
    }
}

/// `mask` scaled by `by`, pixel by pixel.
fn multiply(mask: &mut Mask, by: &Mask) {
    for (a, b) in mask.data_mut().iter_mut().zip(by.data()) {
        let product = (u16::from(*a) * u16::from(*b) + 127) / 255;
        *a = u8::try_from(product).unwrap_or(u8::MAX);
    }
}

/// A mask that lets everything through.
fn full_mask(width: u32, height: u32) -> Option<Mask> {
    let mut mask = Mask::new(width, height)?;
    mask.data_mut().fill(255);
    Some(mask)
}

/// The border area: the border box less the padding box, whose corner radii shrink by the
/// adjoining widths (CSS Backgrounds 3, 5.2).
fn ring(outer: &RoundedRect, top: f32, right: f32, bottom: f32, left: f32) -> Option<SkPath> {
    ring_between(outer, &inset(outer, [top, right, bottom, left]))
}

/// `outer` moved in by `[top, right, bottom, left]`, its radii shrunk by the same amounts, as
/// CSS shrinks a border box's radii to the padding box's.
fn inset(outer: &RoundedRect, [top, right, bottom, left]: [f32; 4]) -> RoundedRect {
    let rect = outer.rect;
    let inner_rect = Rect::from_xywh(
        rect.origin.x.get() + left,
        rect.origin.y.get() + top,
        rect.size.width.get() - left - right,
        rect.size.height.get() - top - bottom,
    );
    let shrink = |r: Radius, dx: f32, dy: f32| Radius {
        x: Px((r.x.get() - dx).max(0.0)),
        y: Px((r.y.get() - dy).max(0.0)),
    };
    let r = outer.radii;
    RoundedRect::new(
        inner_rect,
        CornerRadii {
            top_left: shrink(r.top_left, left, top),
            top_right: shrink(r.top_right, right, top),
            bottom_right: shrink(r.bottom_right, right, bottom),
            bottom_left: shrink(r.bottom_left, left, bottom),
        },
    )
}

/// How Chrome strokes a dotted or dashed border side (Blink's `StrokeData`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pattern {
    /// The length of a dash, or a dot's diameter.
    dash: f32,
    /// The gap the layout aims for before it is fitted to the line.
    gap: f32,
    /// Round dots: dashes of (almost) no length with round caps.
    round: bool,
    /// Whether the gap is fitted to the line. Chrome fits the gap of a dashed border to the
    /// line it runs along, but a dotted border up to 3px wide keeps a gap of one width
    /// however long the line is (`DashEffectFromStrokeStyle`).
    fit: bool,
}

impl Pattern {
    /// The pattern of a side of `style` (dotted or dashed) `width` wide.
    fn of(style: BorderStyle, width: f32) -> Self {
        match style {
            // Blink draws dots up to 3px wide as squares (`StrokeIsDashed`), round above.
            BorderStyle::Dotted => Self {
                dash: width,
                gap: width,
                round: width > 3.0,
                // The square dots keep their gap; the round ones space themselves evenly.
                fit: width > 3.0,
            },
            // Three widths on and two off below 3px, two on and one off from 3px
            // (`DashLengthRatio`, `DashGapRatio`).
            _ if width < NATIVE_DASH_MIN_WIDTH => Self {
                dash: 3.0 * width,
                gap: 2.0 * width,
                round: false,
                fit: true,
            },
            _ => Self {
                dash: 2.0 * width,
                gap: width,
                round: false,
                fit: true,
            },
        }
    }

    /// The width of the pen Chrome strokes a rounded border's pattern with: the border's own
    /// width for the round dots, and more than twice that for the dashes and the square dots,
    /// which the border clips to its own width.
    fn pen(self, width: f32) -> f32 {
        if self.round { width } else { width * 2.2 }
    }

    /// The caps and dashes for a line of `length`, closed (the whole ring) or open (one side
    /// from corner to corner). A dashed line too short for two dashes is solid.
    fn stroke(self, length: f32, closed: bool) -> SkStroke {
        // tiny-skia drops a dash of no length, so a round dot is a dash of a hair with caps.
        const HAIR: f32 = 1.0e-4;
        let Self {
            dash,
            gap,
            round,
            fit,
        } = self;
        let intervals = if round {
            // Blink trims a hundredth off the spacing so rounding along the line keeps the
            // end dot; a line too short for two dots gets one, the next being past its end.
            let spacing = if length < 2.0 * dash {
                2.0 * dash
            } else {
                dash_gap(length, dash, gap, closed).map_or(2.0 * dash, |gap| gap + dash - 0.01)
            };
            Some(vec![HAIR, spacing - HAIR])
        } else if length <= 2.0 * dash {
            // No room for two dashes: Blink draws the line solid.
            None
        } else {
            // Blink scales the dash and the gap together when the line holds no more than
            // two dashes and the gaps between them.
            let gaps = if closed { gap } else { 0.0 };
            let two = 2.0f32.mul_add(dash, gap) + gaps;
            if length <= two {
                let scale = length / two;
                Some(vec![dash * scale, gap * scale])
            } else if fit {
                // The gap is fitted to the line, so that the dashes fill it.
                dash_gap(length, dash, gap, closed).map(|gap| vec![dash, gap])
            } else {
                Some(vec![dash, gap])
            }
        };
        SkStroke {
            line_cap: if round { SkCap::Round } else { SkCap::Butt },
            dash: intervals.and_then(|intervals| StrokeDash::new(intervals, 0.0)),
            ..SkStroke::default()
        }
    }
}

/// True when every side is visible and draws the same opaque dots or dashes, so the border
/// needs no division into sides.
fn is_one_opaque_pattern(sides: &[&crate::domain::border::BorderSide; 4]) -> bool {
    let [first, ..] = sides;
    matches!(first.style, BorderStyle::Dotted | BorderStyle::Dashed)
        && first.color.a >= 1.0
        && sides.iter().all(|side| {
            side.is_visible()
                && side.style == first.style
                && side.color == first.color
                && (side.width.get() - first.width.get()).abs() < f32::EPSILON
        })
}

/// The area between two nested rounded rectangles, for the even-odd rule.
fn ring_between(outer: &RoundedRect, inner: &RoundedRect) -> Option<SkPath> {
    let mut builder = tiny_skia::PathBuilder::new();
    builder.push_path(&shapes::rounded_rect(outer)?);
    // Borders wider than the box leave no hole.
    if let Some(hole) = shapes::rounded_rect(inner) {
        builder.push_path(&hole);
    }
    builder.finish()
}

/// Which way a side of a 3D border style is shaded.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shade {
    Dark,
    Light,
}

/// The colour a side of a 3D border style is drawn in, as Chrome computes it: the brightest
/// channel moved a third down (dark) or up (light), the others scaled with it. `#888` gives
/// `#343434` and `#dddddd`.
fn shaded(color: Rgba, shade: Shade) -> Rgba {
    let c = color.gamut_mapped_srgb();
    let v = c.r.max(c.g).max(c.b);
    if v <= 0.0 {
        // Black has nothing to scale: it lightens to a fixed grey and does not darken.
        return match shade {
            Shade::Dark => Rgba::srgb(0.0, 0.0, 0.0, c.a),
            Shade::Light => Rgba::srgb(84.0 / 255.0, 84.0 / 255.0, 84.0 / 255.0, c.a),
        };
    }
    let multiplier = match shade {
        Shade::Dark => ((v - 0.33) / v).max(0.0),
        Shade::Light => (v + 0.33).min(1.0) / v,
    };
    // Chrome truncates channels scaled to just under 256.
    let channel = |x: f32| (x * multiplier * 255.99).floor() / 255.0;
    Rgba::srgb(channel(c.r), channel(c.g), channel(c.b), c.a)
}

/// The four mitred regions of a border box with widths `[top, right, bottom, left]`: each side
/// runs from the outer corners of the box towards the inner corners of the padding box, as CSS
/// divides the corners between neighbouring sides. Where a corner's curve reaches further in
/// than the inner corner, its mitre runs on along the same line until it passes the curve, but
/// never past the middle of the box, so each side keeps its half of the curve.
fn side_regions(outer: &RoundedRect, [top, right, bottom, left]: [f32; 4]) -> [[Point; 4]; 4] {
    let rect = outer.rect;
    let (x0, y0) = (rect.origin.x.get(), rect.origin.y.get());
    let (x1, y1) = (rect.right().get(), rect.bottom().get());
    let (half_w, half_h) = (rect.size.width.get() / 2.0, rect.size.height.get() / 2.0);
    let p = |x: f32, y: f32| Point::new(Px(x), Px(y));
    // How far in from a corner its mitre ends, across and down, for the widths of the sides
    // that meet there.
    let reach = |across: f32, down: f32, radius: Radius| {
        let (mut scale, mut limit) = (1.0f32, f32::INFINITY);
        if across > 0.0 {
            scale = scale.max(radius.x.get() / across);
            limit = limit.min(half_w / across);
        }
        if down > 0.0 {
            scale = scale.max(radius.y.get() / down);
            limit = limit.min(half_h / down);
        }
        let scale = scale.min(limit).max(1.0);
        (across * scale, down * scale)
    };
    let r = outer.radii;
    let (tl, tr) = (reach(left, top, r.top_left), reach(right, top, r.top_right));
    let (br, bl) = (
        reach(right, bottom, r.bottom_right),
        reach(left, bottom, r.bottom_left),
    );
    let (tl, tr) = (p(x0 + tl.0, y0 + tl.1), p(x1 - tr.0, y0 + tr.1));
    let (br, bl) = (p(x1 - br.0, y1 - br.1), p(x0 + bl.0, y1 - bl.1));
    [
        [p(x0, y0), p(x1, y0), tr, tl],
        [p(x1, y0), p(x1, y1), br, tr],
        [p(x1, y1), p(x0, y1), bl, br],
        [p(x0, y1), p(x0, y0), tl, bl],
    ]
}

#[cfg(test)]
mod dash_tests {
    use super::{BorderStyle, Pattern, side_regions};
    use crate::domain::geometry::{CornerRadii, Point, Px, Radius, Rect, RoundedRect};

    #[test]
    fn a_dashed_line_with_room_for_two_dashes_is_dashed_and_a_shorter_one_solid() {
        let pattern = Pattern::of(BorderStyle::Dashed, 2.0);
        assert!(pattern.stroke(16.0, false).dash.is_some());
        assert!(pattern.stroke(12.0, false).dash.is_none());
        // Round dots always stay dots, one when the line has no room for two.
        assert!(
            Pattern::of(BorderStyle::Dotted, 6.0)
                .stroke(8.0, false)
                .dash
                .is_some()
        );
    }

    #[test]
    fn dots_are_square_up_to_three_pixels_and_round_above() {
        assert!(!Pattern::of(BorderStyle::Dotted, 3.0).round);
        assert!(Pattern::of(BorderStyle::Dotted, 4.0).round);
        let thin = Pattern::of(BorderStyle::Dashed, 2.0);
        assert_eq!((thin.dash, thin.gap), (6.0, 4.0));
        let wide = Pattern::of(BorderStyle::Dashed, 3.0);
        assert_eq!((wide.dash, wide.gap), (6.0, 3.0));
    }

    #[test]
    fn a_mitre_runs_past_a_curve_deeper_than_the_border() {
        let outer = RoundedRect::new(
            Rect::from_xywh(0.0, 0.0, 120.0, 80.0),
            CornerRadii::uniform(Radius::circular(Px(30.0))),
        );
        let [top, ..] = side_regions(&outer, [6.0; 4]);
        // The top-left mitre ends where the curve's 30px reach ends, not at the 6px inner corner.
        assert_eq!(top[3], Point::new(Px(30.0), Px(30.0)));
        // It stops at the middle of the box when the curve reaches past it.
        let tall = RoundedRect::new(
            Rect::from_xywh(0.0, 0.0, 40.0, 40.0),
            CornerRadii::uniform(Radius::circular(Px(20.0))),
        );
        let [top, ..] = side_regions(&tall, [2.0; 4]);
        assert_eq!(top[3], Point::new(Px(20.0), Px(20.0)));
        // Square corners keep the inner corner.
        let square = RoundedRect::new(outer.rect, CornerRadii::default());
        let [top, ..] = side_regions(&square, [6.0, 4.0, 6.0, 2.0]);
        assert_eq!(top[3], Point::new(Px(2.0), Px(6.0)));
    }
}
