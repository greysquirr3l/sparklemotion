//! Stacking-context effects: opacity, transform, filters, blending, masks, and `clip-path`.

use blitz_dom::Node;
use style::computed_values::filter::single_value::T as StyloFilter;
use style::computed_values::isolation::T as StyloIsolation;
use style::computed_values::mix_blend_mode::T as StyloBlend;
use style::properties::ComputedValues;
use style::values::computed::basic_shape::{BasicShape, ClipPath};
use style::values::computed::{CSSPixelLength, Contain, LengthPercentage};
use style::values::generics::basic_shape::{
    GenericBasicShape, GenericShapeRadius, ShapeBox, ShapeGeometryBox,
};
use style::values::generics::image::GenericImage;
use style::values::generics::position::GenericPositionOrAuto;
use style::values::specified::box_::WillChangeBits;

use crate::domain::geometry::{Affine2, Point, Px, Rect};
use crate::domain::ids::NodeId;
use crate::domain::path::{Path, PathCommand};
use crate::domain::stacking::{
    BlendMode, Filter, Isolation, Mask, MaskMode, MaskSource, Opacity, PushStackingContextItem,
    Transform,
};

use super::diagnostics::DiagnosticKind;
use super::geometry::{BoxGeom, finite};
use super::{Ctx, color, gradient};

fn filter_of(f: &StyloFilter) -> Option<Filter> {
    Some(match f {
        StyloFilter::Blur(r) => Filter::Blur(Px(finite(r.px()))),
        StyloFilter::Brightness(a) => Filter::Brightness(finite(a.0)),
        StyloFilter::Contrast(a) => Filter::Contrast(finite(a.0)),
        StyloFilter::Grayscale(a) => Filter::Grayscale(finite(a.0)),
        StyloFilter::HueRotate(a) => Filter::HueRotate(finite(a.degrees())),
        StyloFilter::Invert(a) => Filter::Invert(finite(a.0)),
        StyloFilter::Opacity(a) => Filter::Opacity(finite(a.0)),
        StyloFilter::Saturate(a) => Filter::Saturate(finite(a.0)),
        StyloFilter::Sepia(a) => Filter::Sepia(finite(a.0)),
        StyloFilter::DropShadow(s) => Filter::DropShadow {
            offset_x: Px(finite(s.horizontal.px())),
            offset_y: Px(finite(s.vertical.px())),
            blur: Px(finite(s.blur.px())),
            color: color::resolve(&s.color, &style::color::AbsoluteColor::BLACK),
        },
        StyloFilter::Url(_) => return None,
    })
}

const fn blend_of(b: StyloBlend) -> BlendMode {
    match b {
        StyloBlend::Multiply => BlendMode::Multiply,
        StyloBlend::Screen => BlendMode::Screen,
        StyloBlend::Overlay => BlendMode::Overlay,
        StyloBlend::Darken => BlendMode::Darken,
        StyloBlend::Lighten => BlendMode::Lighten,
        StyloBlend::ColorDodge => BlendMode::ColorDodge,
        StyloBlend::ColorBurn => BlendMode::ColorBurn,
        StyloBlend::HardLight => BlendMode::HardLight,
        StyloBlend::SoftLight => BlendMode::SoftLight,
        StyloBlend::Difference => BlendMode::Difference,
        StyloBlend::Exclusion => BlendMode::Exclusion,
        StyloBlend::Hue => BlendMode::Hue,
        StyloBlend::Saturation => BlendMode::Saturation,
        StyloBlend::Color => BlendMode::Color,
        StyloBlend::Luminosity => BlendMode::Luminosity,
        _ => BlendMode::Normal,
    }
}

/// True when the element has a `mask-image` layer.
fn has_mask(style: &ComputedValues) -> bool {
    style
        .get_svg()
        .mask_image
        .0
        .iter()
        .any(|i| !matches!(i, GenericImage::None))
}

/// `will-change` values that create a stacking context before the property ever changes.
const WILL_CHANGE_CONTEXT: WillChangeBits = WillChangeBits::STACKING_CONTEXT_UNCONDITIONAL
    .union(WillChangeBits::TRANSFORM)
    .union(WillChangeBits::OPACITY)
    .union(WillChangeBits::PERSPECTIVE);

/// True when the style makes a stacking context. This is the CSS Positioned Layout 3 list,
/// extended with the properties Blitz leaves out (blend mode, `will-change`, `contain: paint`).
fn forms_context(style: &ComputedValues, flex_item: bool, has_transform: bool) -> bool {
    use style::computed_values::position::T as Position;
    let effects = style.get_effects();
    let z = !style.clone_z_index().is_auto();
    let positioned_with_z = match style.clone_position() {
        Position::Fixed | Position::Sticky => true,
        Position::Relative | Position::Absolute => z,
        Position::Static => z && flex_item,
    };
    let will_change = style
        .get_box()
        .will_change
        .bits
        .intersects(WILL_CHANGE_CONTEXT);
    effects.opacity < 1.0
        || has_transform
        || !effects.filter.0.is_empty()
        || !effects.backdrop_filter.0.is_empty()
        || blend_of(effects.mix_blend_mode) != BlendMode::Normal
        || style.get_box().isolation == StyloIsolation::Isolate
        || has_mask(style)
        || !matches!(style.clone_clip_path(), ClipPath::None)
        || positioned_with_z
        || will_change
        || style.get_box().clone_contain().contains(Contain::PAINT)
}

/// Blitz's local transform, about the box origin, moved into document space.
fn document_transform(node: &Node, origin: Point) -> Option<Transform> {
    let local = node.transform().as_deref()?.as_coeffs();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "matrix entries are small; f32 is the domain precision"
    )]
    let [a, b, c, d, e, f] = local.map(|v| v as f32);
    Some(Transform::Affine(
        Affine2::translate(-origin.x.0, -origin.y.0)
            .then(Affine2 { a, b, c, d, e, f })
            .then(Affine2::translate(origin.x.0, origin.y.0)),
    ))
}

/// The area the context's content can reach: the border box, its filter reach, and the
/// scrollable overflow.
fn content_bounds(ctx: &Ctx<'_>, node: &Node, geom: &BoxGeom, reach: f32) -> Rect {
    let origin = geom.border.rect.origin;
    let bounds = super::geometry::inflate(geom.border.rect, reach);
    let scale = f64::from(ctx.scale.max(f32::MIN_POSITIVE));
    let overflow = *node.scrollable_overflow();
    #[expect(clippy::cast_possible_truncation, reason = "layout values fit f32")]
    let extent = |v: f64| finite((v / scale) as f32);
    let overflow_rect = Rect::from_xywh(
        origin.x.0 + extent(overflow.x0),
        origin.y.0 + extent(overflow.y0),
        extent(overflow.x1 - overflow.x0),
        extent(overflow.y1 - overflow.y0),
    );
    if overflow_rect.is_empty() {
        return bounds;
    }
    let left = bounds.origin.x.0.min(overflow_rect.origin.x.0);
    let top = bounds.origin.y.0.min(overflow_rect.origin.y.0);
    let right = bounds.right().0.max(overflow_rect.right().0);
    let bottom = bounds.bottom().0.max(overflow_rect.bottom().0);
    Rect::from_xywh(left, top, right - left, bottom - top)
}

fn filter_reach(filters: &[Filter]) -> f32 {
    filters
        .iter()
        .map(|f| match f {
            Filter::Blur(r) => r.0 * 3.0,
            Filter::DropShadow {
                blur,
                offset_x,
                offset_y,
                ..
            } => blur.0.mul_add(3.0, offset_x.0.abs().max(offset_y.0.abs())),
            _ => 0.0,
        })
        .fold(0.0_f32, f32::max)
}

/// The element's stacking context, or `None` when it forms none.
pub(super) fn stacking_context(
    ctx: &mut Ctx<'_>,
    node: &Node,
    style: &ComputedValues,
    geom: &BoxGeom,
    flex_item: bool,
    id: NodeId,
) -> Option<PushStackingContextItem> {
    let transform = document_transform(node, geom.border.rect.origin);
    if !forms_context(style, flex_item, transform.is_some()) {
        return None;
    }
    let effects = style.get_effects();
    let filters: Vec<Filter> = effects.filter.0.iter().filter_map(filter_of).collect();
    let backdrop: Vec<Filter> = effects
        .backdrop_filter
        .0
        .iter()
        .filter_map(filter_of)
        .collect();
    let reach = filter_reach(&filters).max(filter_reach(&backdrop));
    let isolate = style.get_box().isolation == StyloIsolation::Isolate;
    Some(PushStackingContextItem {
        node: id,
        bounds: content_bounds(ctx, node, geom, reach),
        opacity: Opacity::new(if effects.opacity.is_finite() {
            effects.opacity
        } else {
            1.0
        }),
        transform: transform.unwrap_or(Transform::Identity),
        filters,
        backdrop_filters: backdrop,
        blend_mode: blend_of(effects.mix_blend_mode),
        mask: if has_mask(style) {
            mask_of(ctx, node, style, geom, id)
        } else {
            None
        },
        isolation: if isolate {
            Isolation::Isolate
        } else {
            Isolation::Auto
        },
    })
}

/// The first mask layer: a gradient or a loaded image over the border box.
fn mask_of(
    ctx: &mut Ctx<'_>,
    node: &Node,
    style: &ComputedValues,
    geom: &BoxGeom,
    id: NodeId,
) -> Option<Mask> {
    let svg = style.get_svg();
    let rect = geom.border.rect;
    let mode = match svg.mask_mode.0.first() {
        Some(style::properties::generated::longhands::mask_mode::single_value::computed_value::T::Luminance) => {
            MaskMode::Luminance
        }
        _ => MaskMode::Alpha,
    };
    let source = match svg.mask_image.0.first()? {
        GenericImage::Gradient(g) => {
            let converted = gradient::convert(g, rect.size, &style.clone_color())?;
            MaskSource::Gradient(converted)
        }
        GenericImage::Url(_) => {
            let blitz_dom::node::ImageData::Raster(raster) = node
                .element_data()?
                .mask_images
                .first()
                .and_then(Option::as_ref)
                .map(|r| &r.image)?
            else {
                ctx.diag.note(DiagnosticKind::UnsupportedImageValue, id);
                return None;
            };
            let resource = ctx
                .resources
                .image(
                    raster.data.id(),
                    raster.width,
                    raster.height,
                    raster.data.data(),
                )
                .ok()?;
            MaskSource::Image(resource)
        }
        _ => {
            ctx.diag.note(DiagnosticKind::UnsupportedImageValue, id);
            return None;
        }
    };
    Some(Mask { source, rect, mode })
}

/// The `clip-path` as a path in document pixels, when it is a basic shape or a box.
pub(super) fn clip_path(
    ctx: &mut Ctx<'_>,
    style: &ComputedValues,
    geom: &BoxGeom,
    id: NodeId,
) -> Option<Path> {
    let (shape, reference) = match style.clone_clip_path() {
        ClipPath::None => return None,
        ClipPath::Url(_) => {
            ctx.diag.note(DiagnosticKind::ClipPathSkipped, id);
            return None;
        }
        ClipPath::Box(b) => {
            return Some(rect_path(reference_box(b, geom)));
        }
        ClipPath::Shape(shape, b) => (shape, reference_box(b, geom)),
    };
    let path = shape_path(&shape, reference);
    if path.is_none() {
        ctx.diag.note(DiagnosticKind::ClipPathSkipped, id);
    }
    path
}

const fn reference_box(b: ShapeGeometryBox, geom: &BoxGeom) -> Rect {
    match b {
        ShapeGeometryBox::ShapeBox(ShapeBox::PaddingBox) => geom.padding.rect,
        ShapeGeometryBox::FillBox | ShapeGeometryBox::ShapeBox(ShapeBox::ContentBox) => {
            geom.content.rect
        }
        _ => geom.border.rect,
    }
}

fn rect_path(r: Rect) -> Path {
    let p = |x: Px, y: Px| Point::new(x, y);
    Path {
        commands: vec![
            PathCommand::MoveTo(p(r.origin.x, r.origin.y)),
            PathCommand::LineTo(p(r.right(), r.origin.y)),
            PathCommand::LineTo(p(r.right(), r.bottom())),
            PathCommand::LineTo(p(r.origin.x, r.bottom())),
            PathCommand::Close,
        ],
    }
}

fn lp(v: &LengthPercentage, basis: f32) -> f32 {
    finite(v.resolve(CSSPixelLength::new(basis)).px())
}

fn ellipse_path(cx: f32, cy: f32, rx: f32, ry: f32) -> Path {
    // Four cubic arcs; 0.552_284_8 is the standard control-point distance for a quarter circle.
    const K: f32 = 0.552_284_8;
    let pt = |x: f32, y: f32| Point::new(Px(x), Px(y));
    Path {
        commands: vec![
            PathCommand::MoveTo(pt(cx + rx, cy)),
            PathCommand::CubicTo(
                pt(cx + rx, cy + K * ry),
                pt(cx + K * rx, cy + ry),
                pt(cx, cy + ry),
            ),
            PathCommand::CubicTo(
                pt(cx - K * rx, cy + ry),
                pt(cx - rx, cy + K * ry),
                pt(cx - rx, cy),
            ),
            PathCommand::CubicTo(
                pt(cx - rx, cy - K * ry),
                pt(cx - K * rx, cy - ry),
                pt(cx, cy - ry),
            ),
            PathCommand::CubicTo(
                pt(cx + K * rx, cy - ry),
                pt(cx + rx, cy - K * ry),
                pt(cx + rx, cy),
            ),
            PathCommand::Close,
        ],
    }
}

fn radius(
    r: &GenericShapeRadius<LengthPercentage>,
    basis: f32,
    near: (f32, f32),
    far: (f32, f32),
) -> f32 {
    match r {
        GenericShapeRadius::Length(v) => lp(&v.0, basis),
        GenericShapeRadius::ClosestSide => near.0.min(near.1).max(0.0),
        GenericShapeRadius::FarthestSide => far.0.max(far.1),
        GenericShapeRadius::ClosestCorner => near.0.max(0.0).hypot(near.1.max(0.0)),
        GenericShapeRadius::FarthestCorner => far.0.hypot(far.1),
    }
}

fn shape_path(shape: &BasicShape, r: Rect) -> Option<Path> {
    let (ox, oy) = (r.origin.x.0, r.origin.y.0);
    let (w, h) = (r.size.width.0, r.size.height.0);
    let centre = |p: &GenericPositionOrAuto<style::values::computed::Position>| match p {
        GenericPositionOrAuto::Auto => (ox + w / 2.0, oy + h / 2.0),
        GenericPositionOrAuto::Position(p) => (ox + lp(&p.horizontal, w), oy + lp(&p.vertical, h)),
    };
    // Distances from the centre to the nearest and farthest sides on each axis.
    let sides = |cx: f32, cy: f32| {
        let (dx, dy) = (cx - ox, cy - oy);
        (
            ((dx).min(w - dx), (dy).min(h - dy)),
            ((dx).max(w - dx), (dy).max(h - dy)),
        )
    };
    match shape {
        GenericBasicShape::Circle(c) => {
            let (cx, cy) = centre(&c.position);
            let (near, far) = sides(cx, cy);
            let rad = radius(&c.radius, w.hypot(h) / std::f32::consts::SQRT_2, near, far);
            Some(ellipse_path(cx, cy, rad, rad))
        }
        GenericBasicShape::Ellipse(e) => {
            let (cx, cy) = centre(&e.position);
            let (near, far) = sides(cx, cy);
            let rx = radius(&e.semiaxis_x, w, (near.0, near.0), (far.0, far.0));
            let ry = radius(&e.semiaxis_y, h, (near.1, near.1), (far.1, far.1));
            Some(ellipse_path(cx, cy, rx, ry))
        }
        GenericBasicShape::Polygon(p) => {
            let mut commands = Vec::with_capacity(p.coordinates.len() + 1);
            for (i, c) in p.coordinates.iter().enumerate() {
                let at = Point::new(Px(ox + lp(&c.0, w)), Px(oy + lp(&c.1, h)));
                commands.push(if i == 0 {
                    PathCommand::MoveTo(at)
                } else {
                    PathCommand::LineTo(at)
                });
            }
            if commands.is_empty() {
                return None;
            }
            commands.push(PathCommand::Close);
            Some(Path { commands })
        }
        GenericBasicShape::Rect(inset) => {
            let top = lp(&inset.rect.0, h);
            let right = lp(&inset.rect.1, w);
            let bottom = lp(&inset.rect.2, h);
            let left = lp(&inset.rect.3, w);
            let rect = Rect::from_xywh(ox + left, oy + top, w - left - right, h - top - bottom);
            (!rect.is_empty()).then(|| rect_path(rect))
        }
        GenericBasicShape::PathOrShape(_) => None,
    }
}
