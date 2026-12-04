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

use super::filter::{self, Similarity};
use super::{shader, shapes};
use crate::adapters::primary::paint::RasterOutput;
use crate::domain::border::{BorderItem, BorderStyle, mitre_trapezoids};
use crate::domain::clip::ClipShape;
use crate::domain::fill::{Fill, FillItem};
use crate::domain::geometry::{CornerRadii, Px, Radius, Rect, RoundedRect};
use crate::domain::item::DisplayItem;
use crate::domain::path::{FillRule, LineCap, LineJoin, PathItem, PathPaint};
use crate::domain::region::drawn_area;
use crate::domain::resources::{ImageData, ResourceTable};
use crate::domain::stacking::{
    BlendMode, Filter, Mask as CssMask, MaskMode, MaskSource, PushStackingContextItem,
    Transform as CssTransform,
};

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
    for item in items {
        canvas.item(item);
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

/// True for the items this slice of the rasteriser draws faithfully.
fn supported(item: &DisplayItem) -> bool {
    match item {
        DisplayItem::Fill(_)
        | DisplayItem::Border(_)
        | DisplayItem::Path(_)
        | DisplayItem::PushClip(_)
        | DisplayItem::PopClip(_)
        | DisplayItem::PopStackingContext(_) => true,
        DisplayItem::PushStackingContext(context) => {
            context.backdrop_filters.is_empty()
                && context.blend_mode == BlendMode::Normal
                && match context.transform {
                    CssTransform::Identity | CssTransform::Affine(_) => true,
                    CssTransform::Matrix(m) => m.as_affine().is_some(),
                }
        }
        DisplayItem::BoxShadow(_) | DisplayItem::GlyphRun(_) | DisplayItem::Image(_) => false,
    }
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
        layer: Option<Layer>,
    },
}

/// What happens to a context's offscreen layer when it is composited back: its filters run
/// first, then its mask, then its opacity (Filter Effects 1, 3: filter, clipping, masking,
/// opacity).
struct Layer {
    opacity: f32,
    filters: Vec<Filter>,
    /// How the filters' coordinate space maps to device pixels.
    space: Similarity,
    /// The `mask-image` coverage, in device pixels.
    mask: Option<Mask>,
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

    fn item(&mut self, item: &DisplayItem) {
        match item {
            DisplayItem::Fill(fill) => self.fill(fill),
            DisplayItem::Border(border) => self.border(border),
            DisplayItem::Path(path) => self.path(path),
            DisplayItem::PushClip(clip) => self.push_clip(&clip.shape),
            DisplayItem::PushStackingContext(context) => self.push_context(context),
            DisplayItem::PopClip(_) | DisplayItem::PopStackingContext(_) => self.pop(),
            DisplayItem::BoxShadow(_) | DisplayItem::GlyphRun(_) | DisplayItem::Image(_) => {}
        }
    }

    fn paint_path(&mut self, path: &SkPath, fill: &Fill, area: Rect, rule: SkFillRule) {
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
            target.fill_path(path, &paint, rule, transform, mask.as_ref());
        }
        self.mask = mask;
    }

    fn fill(&mut self, fill: &FillItem) {
        if let Some(path) = shapes::rounded_rect(&fill.shape) {
            self.paint_path(&path, &fill.fill, fill.shape.rect, SkFillRule::Winding);
        }
    }

    /// Every visible side is drawn solid; dashed, dotted, double and the 3D styles come with
    /// the border slice.
    fn border(&mut self, border: &BorderItem) {
        let rect = border.shape.rect;
        let (w, h) = (rect.size.width.get(), rect.size.height.get());
        let outer = RoundedRect::new(rect, shapes::fitted(border.shape.radii, w, h));
        let width = |side: &crate::domain::border::BorderSide| {
            if side.is_visible() { side.width.get() } else { 0.0 }
        };
        let (top, right, bottom, left) = (
            width(&border.top),
            width(&border.right),
            width(&border.bottom),
            width(&border.left),
        );
        let ring = ring(&outer, top, right, bottom, left);
        let Some(ring) = ring else {
            return;
        };
        let mut sides = border.visible_sides();
        let uniform = border.has_uniform_color();
        if uniform {
            if let Some(first) = sides.next() {
                self.paint_path(&ring, &Fill::Solid(first.color), rect, SkFillRule::EvenOdd);
            }
            return;
        }
        // One colour per side: each side is its mitred trapezoid cut to the ring.
        let mut solid = border.clone();
        solid.shape = RoundedRect::square(rect);
        for side in [
            &mut solid.top,
            &mut solid.right,
            &mut solid.bottom,
            &mut solid.left,
        ] {
            if side.is_visible() {
                side.style = BorderStyle::Solid;
            }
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
        let outer_mask = self.mask.replace(cut);
        for trapezoid in mitre_trapezoids(&solid) {
            if let Some(path) = shapes::polygon(&trapezoid.corners) {
                let fill = Fill::Solid(trapezoid.side.color);
                self.paint_path(&path, &fill, rect, SkFillRule::Winding);
            }
        }
        self.mask = outer_mask;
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
        };
        let (width, height) = self.layers.last().map_or((0, 0), |p| (p.width(), p.height()));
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

    fn push_context(&mut self, context: &PushStackingContextItem) {
        let outer = self.transform;
        let local = match context.transform {
            CssTransform::Identity => None,
            CssTransform::Affine(t) => Some(t),
            CssTransform::Matrix(m) => m.as_affine(),
        };
        // CSS transforms are in document space, applied before the device mapping. The
        // context's filters run in the space its own transform maps from.
        let inner = local.map_or(outer, |t| {
            outer.pre_concat(Transform::from_row(t.a, t.b, t.c, t.d, t.e, t.f))
        });
        let plain = context.opacity.is_opaque() && context.filters.is_empty();
        let layer = if plain && context.mask.is_none() {
            None
        } else {
            let (width, height) = self.layers.last().map_or((0, 0), |p| (p.width(), p.height()));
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
            if let (Some(space), Some(mask), Some(pixmap)) =
                (space, mask, Pixmap::new(width, height))
            {
                self.layers.push(pixmap);
                Some(Layer {
                    opacity: context.opacity.get(),
                    filters: context.filters.clone(),
                    space,
                    mask,
                })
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
        });
        self.transform = inner;
    }

    fn pop(&mut self) {
        match self.scopes.pop() {
            Some(Scope::Clip { mask }) => self.mask = mask,
            Some(Scope::Context {
                mask,
                transform,
                layer,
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
                        ..PixmapPaint::default()
                    };
                    let combined = match (layer.mask, &self.mask) {
                        (Some(mut own), Some(clip)) => {
                            multiply(&mut own, clip);
                            Some(own)
                        }
                        (Some(own), None) => Some(own),
                        (None, clip) => clip.clone(),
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
    let inner = RoundedRect::new(
        inner_rect,
        CornerRadii {
            top_left: shrink(r.top_left, left, top),
            top_right: shrink(r.top_right, right, top),
            bottom_right: shrink(r.bottom_right, right, bottom),
            bottom_left: shrink(r.bottom_left, left, bottom),
        },
    );
    let mut builder = tiny_skia::PathBuilder::new();
    builder.push_path(&shapes::rounded_rect(outer)?);
    // Borders wider than the box leave no hole.
    if let Some(hole) = shapes::rounded_rect(&inner) {
        builder.push_path(&hole);
    }
    builder.finish()
}
