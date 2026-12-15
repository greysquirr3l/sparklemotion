//! Property bindings, after `WebRender`'s.
//!
//! An opacity or a transform that a transition drives is bound rather than fixed, and each frame
//! supplies its value from the clock, so the animation needs no style or layout pass and no new
//! display list.
//!
//! The values are pure functions of the time passed in, so the same clock value always gives
//! the same frame.

use super::animation::{Easing, Timing};
use super::geometry::Point;
use super::ids::NodeId;
use super::timeline::keyframe_interval;
use super::transform::Affine2;
use super::transform_list::TransformParts;

/// A bound value.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum BoundValue {
    /// Group opacity, 0 to 1.
    Opacity(f32),
    /// The element's transform (`transform`, `translate`, `scale` and `rotate` together, about
    /// `transform-origin`), in the coordinates of its border box.
    Transform(Affine2),
    /// A transform as CSS writes it, for keyframes: it interpolates property by property and
    /// function by function, and a frame shows it as [`BoundValue::Transform`].
    Parts(TransformParts),
}

/// An opacity or transform transition the frame runs itself.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Binding {
    /// The element.
    pub node: NodeId,
    /// When it started, on the caller's clock, in seconds.
    pub start: f64,
    /// Its duration, delay and easing.
    pub timing: Timing,
    /// Its keyframes: offset 0 to 1 and value, sorted by offset.
    pub frames: Vec<(f64, BoundValue)>,
    /// `transform-origin` in the border box, which a transform turns about.
    pub origin: Point,
    /// The easing between each pair of keyframes, as CSS animations apply
    /// `animation-timing-function`; `timing.easing` then stays linear. A transition has two
    /// keyframes and eases through `timing` instead.
    pub keyframe_easing: Easing,
    /// It keeps its last value after it ends (`animation-fill-mode: forwards`), which the
    /// element's own style does not show.
    pub holds: bool,
}

impl Binding {
    /// A transition from `from` to `to`.
    #[must_use]
    pub fn transition(
        node: NodeId,
        start: f64,
        timing: Timing,
        from: BoundValue,
        to: BoundValue,
        origin: Point,
    ) -> Self {
        Self {
            node,
            start,
            timing,
            frames: vec![(0.0, from), (1.0, to)],
            origin,
            keyframe_easing: Easing::Linear,
            holds: false,
        }
    }

    /// When it stops changing, on the caller's clock.
    #[must_use]
    pub fn end(&self) -> f64 {
        self.start + self.timing.end_time()
    }

    /// True while its value still changes at `now`.
    #[must_use]
    pub fn is_running(&self, now: f64) -> bool {
        now < self.end()
    }

    /// Its value at `now`; `None` when it has no effect then (outside its interval without a
    /// fill), where the element shows its own value.
    ///
    /// ```
    /// use sparklemotion::domain::animation::Timing;
    /// use sparklemotion::domain::binding::{Binding, BoundValue};
    /// use sparklemotion::domain::geometry::Point;
    /// use sparklemotion::domain::ids::NodeId;
    ///
    /// let fade = Binding::transition(
    ///     NodeId(1),
    ///     10.0,
    ///     Timing { duration: 1.0, ..Timing::default() },
    ///     BoundValue::Opacity(0.0),
    ///     BoundValue::Opacity(1.0),
    ///     Point::default(),
    /// );
    /// assert_eq!(fade.value_at(10.25), Some(BoundValue::Opacity(0.25)));
    /// ```
    #[must_use]
    pub fn value_at(&self, now: f64) -> Option<BoundValue> {
        let progress = self.timing.progress(now - self.start)?.value;
        let offsets: Vec<f64> = self.frames.iter().map(|(o, _)| *o).collect();
        let (from, to, t) = keyframe_interval(&offsets, progress)?;
        let t = self.keyframe_easing.ease(t, false);
        let (_, a) = self.frames.get(from)?;
        let (_, b) = self.frames.get(to)?;
        interpolate(a.clone(), b.clone(), t, self.origin)
    }
}

/// The value `t` of the way from `from` to `to`; transforms turn about `origin`. `None` when the
/// two are of different kinds.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "opacity is f32 in the display list"
)]
pub fn interpolate(from: BoundValue, to: BoundValue, t: f64, origin: Point) -> Option<BoundValue> {
    match (from, to) {
        (BoundValue::Opacity(start), BoundValue::Opacity(end)) => {
            let value = f64::from(end - start).mul_add(t, f64::from(start));
            Some(BoundValue::Opacity((value as f32).clamp(0.0, 1.0)))
        }
        (BoundValue::Transform(start), BoundValue::Transform(end)) => Some(BoundValue::Transform(
            interpolate_transform(start, end, origin, t),
        )),
        // Property by property and function by function, as CSS does; lists that do not match
        // go through their matrices.
        (BoundValue::Parts(start), BoundValue::Parts(end)) => {
            Some(BoundValue::Transform(start.toward(&end, t).map_or_else(
                || interpolate_transform(start.affine(origin), end.affine(origin), origin, t),
                |mid| mid.affine(origin),
            )))
        }
        _ => None,
    }
}

/// A 2D transform taken apart: translation, rotation (radians), skew and scale, applied scale
/// first. CSS Transforms 1 interpolates matrices this way.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Parts {
    tx: f64,
    ty: f64,
    angle: f64,
    skew: f64,
    sx: f64,
    sy: f64,
}

#[expect(
    clippy::many_single_char_names,
    reason = "a to d are the CSS matrix entries"
)]
fn decompose(m: Affine2) -> Parts {
    let (a, b, c, d) = (
        f64::from(m.a),
        f64::from(m.b),
        f64::from(m.c),
        f64::from(m.d),
    );
    let sx = a.hypot(b);
    let angle = if sx > 0.0 { b.atan2(a) } else { 0.0 };
    let (sin, cos) = angle.sin_cos();
    let sy = (-c).mul_add(sin, d * cos);
    let skew = if sy == 0.0 {
        0.0
    } else {
        c.mul_add(cos, d * sin) / sy
    };
    Parts {
        tx: f64::from(m.e),
        ty: f64::from(m.f),
        angle,
        skew,
        sx,
        sy,
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the display list's transforms are f32"
)]
fn recompose(p: Parts) -> Affine2 {
    let (sin, cos) = p.angle.sin_cos();
    let k = p.skew * p.sy;
    Affine2 {
        a: (cos * p.sx) as f32,
        b: (sin * p.sx) as f32,
        c: cos.mul_add(k, -(sin * p.sy)) as f32,
        d: sin.mul_add(k, cos * p.sy) as f32,
        e: p.tx as f32,
        f: p.ty as f32,
    }
}

/// `a` to `b`, `t` of the way, both about `origin`: each is taken apart about the origin, the
/// parts move in a straight line (the angle the short way round), and the result is put back.
fn interpolate_transform(a: Affine2, b: Affine2, origin: Point, t: f64) -> Affine2 {
    let (ox, oy) = (origin.x.0, origin.y.0);
    let about = |m: Affine2| {
        Affine2::translate(ox, oy)
            .then(m)
            .then(Affine2::translate(-ox, -oy))
    };
    let (pa, pb) = (decompose(about(a)), decompose(about(b)));
    let mut to_angle = pb.angle;
    let turn = std::f64::consts::TAU;
    if to_angle - pa.angle > turn / 2.0 {
        to_angle -= turn;
    } else if pa.angle - to_angle > turn / 2.0 {
        to_angle += turn;
    }
    let lerp = |x: f64, y: f64| (y - x).mul_add(t, x);
    let mid = recompose(Parts {
        tx: lerp(pa.tx, pb.tx),
        ty: lerp(pa.ty, pb.ty),
        angle: lerp(pa.angle, to_angle),
        skew: lerp(pa.skew, pb.skew),
        sx: lerp(pa.sx, pb.sx),
        sy: lerp(pa.sy, pb.sy),
    });
    Affine2::translate(-ox, -oy)
        .then(mid)
        .then(Affine2::translate(ox, oy))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::animation::Fill;
    use crate::domain::geometry::Px;
    use proptest::prelude::*;

    fn close(a: Affine2, b: Affine2) -> bool {
        [
            (a.a, b.a),
            (a.b, b.b),
            (a.c, b.c),
            (a.d, b.d),
            (a.e, b.e),
            (a.f, b.f),
        ]
        .iter()
        .all(|(x, y)| (x - y).abs() < 1e-3)
    }

    #[test]
    fn a_rotation_about_the_centre_keeps_the_centre_still() {
        let origin = Point::new(Px(50.0), Px(50.0));
        let about = |m: Affine2| {
            Affine2::translate(-50.0, -50.0)
                .then(m)
                .then(Affine2::translate(50.0, 50.0))
        };
        let half = interpolate_transform(
            Affine2::IDENTITY,
            about(Affine2::rotate_degrees(90.0)),
            origin,
            0.5,
        );
        assert!(
            close(half, about(Affine2::rotate_degrees(45.0))),
            "{half:?}"
        );
        let centre = half.apply(origin);
        assert!((centre.x.0 - 50.0).abs() < 1e-3 && (centre.y.0 - 50.0).abs() < 1e-3);
    }

    #[test]
    fn translations_and_scales_move_in_a_straight_line() {
        let from = Affine2::translate(0.0, 0.0);
        let to = Affine2::scale(3.0, 3.0).then(Affine2::translate(100.0, 20.0));
        let half = interpolate_transform(from, to, Point::default(), 0.5);
        assert!(close(
            half,
            Affine2::scale(2.0, 2.0).then(Affine2::translate(50.0, 10.0))
        ));
    }

    #[test]
    fn outside_its_interval_a_binding_without_fill_has_no_value() {
        let binding = Binding::transition(
            NodeId(1),
            0.0,
            Timing {
                duration: 1.0,
                delay: 0.5,
                fill: Fill::None,
                ..Timing::default()
            },
            BoundValue::Opacity(0.0),
            BoundValue::Opacity(1.0),
            Point::default(),
        );
        assert_eq!(binding.value_at(0.25), None);
        assert_eq!(binding.value_at(1.0), Some(BoundValue::Opacity(0.5)));
        assert!(binding.is_running(1.4) && !binding.is_running(1.5));
    }

    proptest! {
        #[test]
        fn taking_a_transform_apart_and_back_gives_it_again(
            a in -4.0f32..4.0, b in -4.0f32..4.0, c in -4.0f32..4.0, d in -4.0f32..4.0,
            e in -500.0f32..500.0, f in -500.0f32..500.0,
        ) {
            let m = Affine2 { a, b, c, d, e, f };
            // A transform that flattens the plane has no single decomposition.
            prop_assume!(a.mul_add(d, -(b * c)).abs() > 1e-2);
            prop_assert!(close(recompose(decompose(m)), m), "{m:?}");
        }

        #[test]
        fn the_ends_of_an_interpolation_are_its_inputs(
            angle in -170.0f32..170.0, s in 0.2f32..3.0, x in -100.0f32..100.0,
        ) {
            let to = Affine2::scale(s, s)
                .then(Affine2::rotate_degrees(angle))
                .then(Affine2::translate(x, 0.0));
            let origin = Point::new(Px(10.0), Px(20.0));
            prop_assert!(close(interpolate_transform(Affine2::IDENTITY, to, origin, 0.0), Affine2::IDENTITY));
            prop_assert!(close(interpolate_transform(Affine2::IDENTITY, to, origin, 1.0), to));
        }
    }
}
