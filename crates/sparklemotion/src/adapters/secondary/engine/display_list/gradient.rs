//! CSS gradients to the domain's gradient fills.
//!
//! A domain gradient spans the box of the item that holds it, so the caller passes the size of
//! the gradient box (the background tile). Stop positions are resolved against the gradient
//! line, then fixed up as CSS Images 3 section 3.5.3 asks: a missing first or last position is
//! 0 or 100%, a position below an earlier one is raised to it, and runs of missing positions
//! are spread evenly. A colour hint becomes a few extra stops that follow its curve.

use style::color::{AbsoluteColor, ColorSpace as StyloSpace};
use style::values::computed::image::LineDirection;
use style::values::computed::{
    Angle, AngleOrPercentage, CSSPixelLength, Color, Gradient, LengthPercentage,
};
use style::values::generics::image::{
    GenericCircle, GenericEllipse, GenericEndingShape, GenericGradient, GenericGradientItem,
    GradientFlags, ShapeExtent,
};
use style::values::specified::position::{HorizontalPositionKeyword, VerticalPositionKeyword};

use crate::domain::color::{ColorSpace, Rgba};
use crate::domain::fill::{
    ColorStop, ColorStops, ConicGradient, Fill, LinearGradient, RadialGradient, Repeat,
};
use crate::domain::geometry::{Point, Px, Size};

use super::MAX_STOPS;
use super::color;
use super::geometry::finite;

/// Intermediate stops sampled for each colour hint.
const HINT_STEPS: usize = 8;
struct Entry {
    color: Rgba,
    position: Option<f32>,
}

/// Stops and hints read from a list of gradient items.
struct Stops {
    entries: Vec<Entry>,
    /// `(index of the stop after the hint, hint position)`.
    hints: Vec<(usize, f32)>,
}

fn collect<P>(
    items: &[GenericGradientItem<Color, P>],
    current: &AbsoluteColor,
    resolve: impl Fn(&P) -> Option<f32>,
) -> Stops {
    let mut entries = Vec::new();
    let mut hints = Vec::new();
    for item in items.iter().take(MAX_STOPS) {
        match item {
            GenericGradientItem::SimpleColorStop(c) => entries.push(Entry {
                color: color::resolve(c, current),
                position: None,
            }),
            GenericGradientItem::ComplexColorStop { color: c, position } => entries.push(Entry {
                color: color::resolve(c, current),
                position: resolve(position).filter(|p| p.is_finite()),
            }),
            GenericGradientItem::InterpolationHint(position) => {
                if let Some(p) = resolve(position).filter(|p| p.is_finite()) {
                    hints.push((entries.len(), p));
                }
            }
        }
    }
    Stops { entries, hints }
}

fn lerp(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let mix = |x: f32, y: f32| x + (y - x) * t;
    Rgba::srgb(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b), mix(a.a, b.a))
}

/// Fills in positions, enforces the order, and expands hints.
fn finish(stops: Stops) -> Vec<ColorStop> {
    let Stops { mut entries, hints } = stops;
    let count = entries.len();
    if count == 0 {
        return Vec::new();
    }
    if let Some(first) = entries.first_mut() {
        first.position.get_or_insert(0.0);
    }
    if let Some(last) = entries.last_mut() {
        last.position.get_or_insert(1.0);
    }
    let mut highest = f32::NEG_INFINITY;
    for entry in &mut entries {
        if let Some(p) = entry.position.as_mut() {
            *p = p.max(highest);
            highest = *p;
        }
    }
    let known: Vec<(usize, f32)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| e.position.map(|p| (i, p)))
        .collect();
    for pair in known.windows(2) {
        if let [(lo_i, lo), (hi_i, hi)] = *pair {
            let gap = hi_i - lo_i;
            for (step, entry) in entries
                .iter_mut()
                .enumerate()
                .skip(lo_i + 1)
                .take(gap.saturating_sub(1))
            {
                #[expect(clippy::cast_precision_loss, reason = "a stop index is far below 2^24")]
                let t = (step - lo_i) as f32 / gap as f32;
                entry.position = Some(lo + (hi - lo) * t);
            }
        }
    }
    let at = |i: usize| {
        entries
            .get(i)
            .and_then(|e| e.position.map(|p| (e.color, p)))
    };
    let mut out: Vec<ColorStop> = Vec::with_capacity(count);
    for i in 0..count {
        let Some((c, p)) = at(i) else { continue };
        if let (Some((hint_after, hint)), Some((prev_color, prev))) = (
            hints.iter().find(|(idx, _)| *idx == i).copied(),
            i.checked_sub(1).and_then(at),
        ) {
            let _ = hint_after;
            expand_hint(&mut out, prev_color, prev, c, p, hint);
        }
        out.push(ColorStop {
            offset: p,
            color: c,
        });
    }
    out
}

/// Adds stops between two stops so the midpoint colour sits at `hint` (CSS Images 3, 3.5.3).
fn expand_hint(out: &mut Vec<ColorStop>, a: Rgba, pa: f32, b: Rgba, pb: f32, hint: f32) {
    let span = pb - pa;
    if span <= f32::EPSILON {
        return;
    }
    let mid = ((hint - pa) / span).clamp(0.001, 0.999);
    let exponent = 0.5_f32.log(mid);
    for step in 1..=HINT_STEPS {
        #[expect(clippy::cast_precision_loss, reason = "a step count of 8")]
        let t = step as f32 / (HINT_STEPS + 1) as f32;
        out.push(ColorStop {
            offset: pa + span * t,
            color: lerp(a, b, t.powf(exponent)),
        });
    }
}

fn domain_stops(stops: Stops) -> Option<ColorStops> {
    let mut list = finish(stops);
    if let [only] = list.as_slice() {
        list.push(*only);
    }
    ColorStops::new(list).ok()
}

/// The domain space for a CSS interpolation space, and whether it had to be approximated.
const fn space_of(space: StyloSpace) -> (ColorSpace, bool) {
    match space {
        StyloSpace::Srgb => (ColorSpace::Srgb, false),
        StyloSpace::SrgbLinear => (ColorSpace::LinearSrgb, false),
        StyloSpace::DisplayP3 => (ColorSpace::DisplayP3, false),
        StyloSpace::Oklab => (ColorSpace::Oklab, false),
        StyloSpace::Oklch => (ColorSpace::Oklab, true),
        _ => (ColorSpace::Srgb, true),
    }
}

fn resolve_lp(lp: &LengthPercentage, basis: f32) -> f32 {
    finite(lp.resolve(CSSPixelLength::new(basis)).px())
}

const fn repeat_of(flags: GradientFlags) -> Repeat {
    if flags.contains(GradientFlags::REPEATING) {
        Repeat::Repeating
    } else {
        Repeat::Clamp
    }
}

/// The CSS angle of a linear gradient line, in degrees, for a box of `w` by `h`.
fn line_angle(direction: LineDirection, w: f32, h: f32) -> f32 {
    let corner = h.atan2(w).to_degrees();
    match direction {
        LineDirection::Angle(a) => a.degrees(),
        LineDirection::Horizontal(HorizontalPositionKeyword::Right) => 90.0,
        LineDirection::Horizontal(HorizontalPositionKeyword::Left) => 270.0,
        LineDirection::Vertical(VerticalPositionKeyword::Top) => 0.0,
        LineDirection::Vertical(VerticalPositionKeyword::Bottom) => 180.0,
        LineDirection::Corner(h_key, v_key) => match (h_key, v_key) {
            (HorizontalPositionKeyword::Right, VerticalPositionKeyword::Top) => corner,
            (HorizontalPositionKeyword::Right, VerticalPositionKeyword::Bottom) => 180.0 - corner,
            (HorizontalPositionKeyword::Left, VerticalPositionKeyword::Bottom) => 180.0 + corner,
            (HorizontalPositionKeyword::Left, VerticalPositionKeyword::Top) => 360.0 - corner,
        },
    }
}

/// True when the gradient lists more stops and hints than the builder keeps. Such a gradient is
/// not painted: cutting its tail would change what it looks like.
pub(super) fn too_long(gradient: &Gradient) -> bool {
    #[expect(
        clippy::match_same_arms,
        reason = "each arm has an item list of a different type"
    )]
    let items = match gradient {
        GenericGradient::Linear {
            items,
            direction: _,
            color_interpolation_method: _,
            flags: _,
            compat_mode: _,
        } => items.len(),
        GenericGradient::Radial {
            items,
            shape: _,
            position: _,
            color_interpolation_method: _,
            flags: _,
            compat_mode: _,
        } => items.len(),
        GenericGradient::Conic {
            items,
            angle: _,
            position: _,
            color_interpolation_method: _,
            flags: _,
        } => items.len(),
    };
    items > MAX_STOPS
}

/// The stops a fill holds, for charging the payload budget.
pub(super) fn stop_count(fill: &Fill) -> usize {
    match fill {
        Fill::Solid(_) => 0,
        Fill::Linear(g) => g.stops.len(),
        Fill::Radial(g) => g.stops.len(),
        Fill::Conic(g) => g.stops.len(),
    }
}

/// True when the gradient interpolates in a space the domain only approximates.
pub(super) const fn approximated(gradient: &Gradient) -> bool {
    let space = match gradient {
        GenericGradient::Linear {
            color_interpolation_method,
            direction: _,
            items: _,
            flags: _,
            compat_mode: _,
        }
        | GenericGradient::Radial {
            color_interpolation_method,
            shape: _,
            position: _,
            items: _,
            flags: _,
            compat_mode: _,
        }
        | GenericGradient::Conic {
            color_interpolation_method,
            angle: _,
            position: _,
            items: _,
            flags: _,
        } => color_interpolation_method.space,
    };
    space_of(space).1
}

/// Converts one gradient for a gradient box of `size`.
pub(super) fn convert(gradient: &Gradient, size: Size, current: &AbsoluteColor) -> Option<Fill> {
    let (w, h) = (size.width.0, size.height.0);
    match gradient {
        GenericGradient::Linear {
            direction,
            color_interpolation_method,
            items,
            flags,
            compat_mode: _,
        } => {
            let angle = line_angle(*direction, w, h);
            let radians = angle.to_radians();
            let length = (w * radians.sin()).abs() + (h * radians.cos()).abs();
            if !(length.is_finite() && length > 0.0) {
                return None;
            }
            let stops = collect(items, current, |p: &LengthPercentage| {
                Some(resolve_lp(p, length) / length)
            });
            let space = space_of(color_interpolation_method.space).0;
            Some(Fill::Linear(LinearGradient {
                angle_degrees: finite(angle),
                stops: domain_stops(stops)?,
                space,
                repeat: repeat_of(*flags),
            }))
        }
        GenericGradient::Radial {
            shape,
            position,
            color_interpolation_method,
            items,
            flags,
            compat_mode: _,
        } => {
            let (cx, cy) = (
                resolve_lp(&position.horizontal, w),
                resolve_lp(&position.vertical, h),
            );
            let (rx, ry) = radii(shape, cx, cy, w, h);
            if !(rx.is_finite() && ry.is_finite() && rx > 0.0 && ry > 0.0) {
                return None;
            }
            let stops = collect(items, current, |p: &LengthPercentage| {
                Some(resolve_lp(p, rx) / rx)
            });
            let space = space_of(color_interpolation_method.space).0;
            Some(Fill::Radial(RadialGradient {
                center: Point::new(Px(cx), Px(cy)),
                radii: Size::new(Px(rx), Px(ry)),
                stops: domain_stops(stops)?,
                space,
                repeat: repeat_of(*flags),
            }))
        }
        GenericGradient::Conic {
            angle,
            position,
            color_interpolation_method,
            items,
            flags,
        } => {
            let stops = collect(items, current, |p: &AngleOrPercentage| match p {
                AngleOrPercentage::Angle(a) => Some(a.degrees() / 360.0),
                AngleOrPercentage::Percentage(pc) => Some(pc.0),
            });
            let space = space_of(color_interpolation_method.space).0;
            let from: &Angle = angle;
            Some(Fill::Conic(ConicGradient {
                center: Point::new(
                    Px(resolve_lp(&position.horizontal, w)),
                    Px(resolve_lp(&position.vertical, h)),
                ),
                from_degrees: finite(from.degrees()),
                stops: domain_stops(stops)?,
                space,
                repeat: repeat_of(*flags),
            }))
        }
    }
}

/// The ending shape's radii for a centre `(cx, cy)` in a `w` by `h` box.
fn radii(
    shape: &GenericEndingShape<
        style::values::generics::NonNegative<CSSPixelLength>,
        style::values::generics::NonNegative<LengthPercentage>,
    >,
    cx: f32,
    cy: f32,
    w: f32,
    h: f32,
) -> (f32, f32) {
    let far_x = cx.max(w - cx);
    let far_y = cy.max(h - cy);
    let near_x = cx.min(w - cx).max(0.0);
    let near_y = cy.min(h - cy).max(0.0);
    match shape {
        GenericEndingShape::Circle(GenericCircle::Radius(r)) => {
            (finite(r.0.px()), finite(r.0.px()))
        }
        GenericEndingShape::Circle(GenericCircle::Extent(e)) => {
            let r = match e {
                ShapeExtent::ClosestSide => near_x.min(near_y),
                ShapeExtent::FarthestSide => far_x.max(far_y),
                ShapeExtent::ClosestCorner => near_x.hypot(near_y),
                _ => far_x.hypot(far_y),
            };
            (r, r)
        }
        GenericEndingShape::Ellipse(GenericEllipse::Radii(x, y)) => {
            (resolve_lp(&x.0, w), resolve_lp(&y.0, h))
        }
        GenericEndingShape::Ellipse(GenericEllipse::Extent(e)) => {
            let root2 = std::f32::consts::SQRT_2;
            match e {
                ShapeExtent::ClosestSide => (near_x, near_y),
                ShapeExtent::FarthestSide => (far_x, far_y),
                ShapeExtent::ClosestCorner => (near_x * root2, near_y * root2),
                _ => (far_x * root2, far_y * root2),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stop(position: Option<f32>, v: f32) -> Entry {
        Entry {
            color: Rgba::srgb(v, v, v, 1.0),
            position,
        }
    }

    fn offsets(stops: &[ColorStop]) -> Vec<f32> {
        stops.iter().map(|s| s.offset).collect()
    }

    #[test]
    fn missing_positions_are_spread_evenly() {
        let out = finish(Stops {
            entries: vec![stop(None, 0.0), stop(None, 0.5), stop(None, 1.0)],
            hints: vec![],
        });
        assert_eq!(offsets(&out), [0.0, 0.5, 1.0]);
    }

    #[test]
    fn a_position_below_an_earlier_one_is_raised() {
        let out = finish(Stops {
            entries: vec![stop(Some(0.6), 0.0), stop(Some(0.2), 1.0)],
            hints: vec![],
        });
        assert_eq!(offsets(&out), [0.6, 0.6]);
    }

    #[test]
    fn a_hint_adds_stops_that_stay_ordered() {
        let out = finish(Stops {
            entries: vec![stop(Some(0.0), 0.0), stop(Some(1.0), 1.0)],
            hints: vec![(1, 0.25)],
        });
        assert_eq!(out.len(), 2 + HINT_STEPS);
        assert!(out.windows(2).all(|w| w[0].offset <= w[1].offset));
        // The colour at the hint is the midpoint of the two stops.
        let at_hint = out
            .iter()
            .min_by(|a, b| (a.offset - 0.25).abs().total_cmp(&(b.offset - 0.25).abs()))
            .expect("stops");
        assert!((at_hint.color.r - 0.5).abs() < 0.15, "{at_hint:?}");
    }

    #[test]
    fn corner_directions_match_the_magic_corner_rule() {
        let square = |k| line_angle(k, 100.0, 100.0);
        assert!(
            (square(LineDirection::Corner(
                HorizontalPositionKeyword::Right,
                VerticalPositionKeyword::Top
            )) - 45.0)
                .abs()
                < 1e-3
        );
        assert!(
            (square(LineDirection::Corner(
                HorizontalPositionKeyword::Left,
                VerticalPositionKeyword::Bottom
            )) - 225.0)
                .abs()
                < 1e-3
        );
    }
}
