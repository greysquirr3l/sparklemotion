//! `clip-path`: basic shapes and reference boxes as a path in document pixels.

use style::properties::ComputedValues;
use style::values::computed::basic_shape::{BasicShape, ClipPath};
use style::values::computed::{CSSPixelLength, LengthPercentage};
use style::values::generics::basic_shape::{
    GenericBasicShape, GenericShapeRadius, ShapeBox, ShapeGeometryBox,
};
use style::values::generics::position::GenericPositionOrAuto;

use crate::domain::geometry::{Point, Px, Rect};
use crate::domain::ids::NodeId;
use crate::domain::path::{Path, PathCommand};

use super::Ctx;
use super::diagnostics::DiagnosticKind;
use super::geometry::{BoxGeom, finite};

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
