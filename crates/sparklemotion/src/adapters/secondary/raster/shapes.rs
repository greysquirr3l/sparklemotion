//! Domain geometry as tiny-skia paths.

use tiny_skia::{Path as SkPath, PathBuilder};

use crate::domain::geometry::{CornerRadii, Point, Radius, Rect, RoundedRect};
use crate::domain::path::{Path, PathCommand};

/// How far along a quarter ellipse the cubic control points sit: 4/3 (sqrt 2 - 1).
const KAPPA: f32 = 0.552_284_8;

/// A rectangle with elliptical corners. Radii that overlap are scaled down together, as CSS
/// Backgrounds 3 (5.5) requires, so the corners never cross.
pub(super) fn rounded_rect(shape: &RoundedRect) -> Option<SkPath> {
    let rect = shape.rect;
    let (x0, y0) = (rect.origin.x.get(), rect.origin.y.get());
    let (w, h) = (rect.size.width.get(), rect.size.height.get());
    if !(w > 0.0 && h > 0.0 && x0.is_finite() && y0.is_finite()) {
        return None;
    }
    let (x1, y1) = (x0 + w, y0 + h);
    if shape.radii.is_zero() {
        return Some(PathBuilder::from_rect(tiny_skia::Rect::from_ltrb(
            x0, y0, x1, y1,
        )?));
    }
    let [tl, tr, br, bl] = fitted(shape.radii, w, h)
        .all()
        .map(|r| (r.x.get(), r.y.get()));
    let mut b = PathBuilder::new();
    b.move_to(x0 + tl.0, y0);
    b.line_to(x1 - tr.0, y0);
    corner(
        &mut b,
        (x1 - tr.0, y0),
        (x1, y0 + tr.1),
        (tr.0, 0.0),
        (0.0, tr.1),
    );
    b.line_to(x1, y1 - br.1);
    corner(
        &mut b,
        (x1, y1 - br.1),
        (x1 - br.0, y1),
        (0.0, br.1),
        (-br.0, 0.0),
    );
    b.line_to(x0 + bl.0, y1);
    corner(
        &mut b,
        (x0 + bl.0, y1),
        (x0, y1 - bl.1),
        (-bl.0, 0.0),
        (0.0, -bl.1),
    );
    b.line_to(x0, y0 + tl.1);
    corner(
        &mut b,
        (x0, y0 + tl.1),
        (x0 + tl.0, y0),
        (0.0, -tl.1),
        (tl.0, 0.0),
    );
    b.close();
    b.finish()
}

/// A quarter ellipse from `from` to `to`; `out` is the tangent leaving `from` and `into` the
/// tangent arriving at `to`, each as long as the radius along it.
fn corner(
    b: &mut PathBuilder,
    from: (f32, f32),
    to: (f32, f32),
    out: (f32, f32),
    into: (f32, f32),
) {
    b.cubic_to(
        KAPPA.mul_add(out.0, from.0),
        KAPPA.mul_add(out.1, from.1),
        KAPPA.mul_add(-into.0, to.0),
        KAPPA.mul_add(-into.1, to.1),
        to.0,
        to.1,
    );
}

/// `radii` scaled by the one factor that keeps every pair of corners on a side from
/// overlapping.
pub(super) fn fitted(radii: CornerRadii, w: f32, h: f32) -> CornerRadii {
    let clean = |r: Radius| Radius {
        x: crate::domain::geometry::Px(r.x.get().max(0.0)),
        y: crate::domain::geometry::Px(r.y.get().max(0.0)),
    };
    let r = CornerRadii {
        top_left: clean(radii.top_left),
        top_right: clean(radii.top_right),
        bottom_right: clean(radii.bottom_right),
        bottom_left: clean(radii.bottom_left),
    };
    let ratio = |side: f32, a: f32, b: f32| if a + b > side { side / (a + b) } else { 1.0 };
    let f = ratio(w, r.top_left.x.get(), r.top_right.x.get())
        .min(ratio(w, r.bottom_left.x.get(), r.bottom_right.x.get()))
        .min(ratio(h, r.top_left.y.get(), r.bottom_left.y.get()))
        .min(ratio(h, r.top_right.y.get(), r.bottom_right.y.get()));
    if f >= 1.0 {
        return r;
    }
    let scale = |r: Radius| Radius {
        x: crate::domain::geometry::Px(r.x.get() * f),
        y: crate::domain::geometry::Px(r.y.get() * f),
    };
    CornerRadii {
        top_left: scale(r.top_left),
        top_right: scale(r.top_right),
        bottom_right: scale(r.bottom_right),
        bottom_left: scale(r.bottom_left),
    }
}

/// A domain path. `None` when it has no drawable segment.
pub(super) fn path(path: &Path) -> Option<SkPath> {
    let mut b = PathBuilder::new();
    for command in &path.commands {
        match *command {
            PathCommand::MoveTo(p) => b.move_to(p.x.get(), p.y.get()),
            PathCommand::LineTo(p) => b.line_to(p.x.get(), p.y.get()),
            PathCommand::QuadTo(c, p) => b.quad_to(c.x.get(), c.y.get(), p.x.get(), p.y.get()),
            PathCommand::CubicTo(c1, c2, p) => b.cubic_to(
                c1.x.get(),
                c1.y.get(),
                c2.x.get(),
                c2.y.get(),
                p.x.get(),
                p.y.get(),
            ),
            PathCommand::Close => b.close(),
        }
    }
    b.finish()
}

/// A closed polygon through `points`.
pub(super) fn polygon(points: &[Point]) -> Option<SkPath> {
    let (first, rest) = points.split_first()?;
    let mut b = PathBuilder::new();
    b.move_to(first.x.get(), first.y.get());
    for p in rest {
        b.line_to(p.x.get(), p.y.get());
    }
    b.close();
    b.finish()
}

/// A plain rectangle.
pub(super) fn rect(rect: Rect) -> Option<SkPath> {
    rounded_rect(&RoundedRect::square(rect))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::geometry::Px;

    #[test]
    fn overlapping_radii_shrink_together() {
        let big = Radius::circular(Px(80.0));
        let radii = fitted(CornerRadii::uniform(big), 100.0, 40.0);
        // The short side (40) holds two radii of 80: everything scales by 40 / 160.
        assert!((radii.top_left.x.get() - 20.0).abs() < 1e-4);
        assert!((radii.bottom_right.y.get() - 20.0).abs() < 1e-4);
        let small = CornerRadii::uniform(Radius::circular(Px(5.0)));
        assert_eq!(fitted(small, 100.0, 40.0), small);
    }

    #[test]
    fn a_rounded_rect_stays_inside_its_box() {
        let shape = RoundedRect::new(
            Rect::from_xywh(10.0, 20.0, 30.0, 40.0),
            CornerRadii::uniform(Radius {
                x: Px(10.0),
                y: Px(5.0),
            }),
        );
        let Some(path) = rounded_rect(&shape) else {
            panic!("a path");
        };
        let b = path.bounds();
        assert!((b.left() - 10.0).abs() < 1e-4 && (b.top() - 20.0).abs() < 1e-4);
        assert!((b.right() - 40.0).abs() < 1e-4 && (b.bottom() - 60.0).abs() < 1e-4);
        assert!(rounded_rect(&RoundedRect::square(Rect::from_xywh(0.0, 0.0, 0.0, 5.0))).is_none());
    }
}
