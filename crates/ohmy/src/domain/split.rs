//! Splitting a fill GPUI cannot draw whole into pieces it can.
//!
//! GPUI's quad holds a two-stop linear gradient. A linear gradient running straight down, up,
//! left or right with any number of stops is the same as a row of adjacent quads, one two-stop
//! gradient between each pair of stops and a solid quad before the first and after the last.
//! (WebRender splits primitives into drawable segments the same way.) Corner radii survive only
//! when each end piece is at least as long as the radii on its side, because the pieces between
//! them are square.

use super::color::{ColorSpace, Rgba};
use super::fill::{ColorStop, LinearGradient, Repeat};
use super::geometry::{CornerRadii, Radius, Rect, RoundedRect};
use super::oklab::Oklab;

/// One piece of a split gradient: a box filled from `from` to `to` along the gradient's
/// direction (a solid piece has `from == to`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinearPiece {
    /// The piece, with the corner radii it keeps.
    pub shape: RoundedRect,
    /// Colour where the piece starts along the gradient direction.
    pub from: Rgba,
    /// Colour where it ends.
    pub to: Rgba,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    Down,
    Up,
    Right,
    Left,
}

fn direction(angle_degrees: f32) -> Option<Direction> {
    if !angle_degrees.is_finite() {
        return None;
    }
    let turn = angle_degrees.rem_euclid(360.0);
    let near = |target: f32| (turn - target).abs() < 1e-3;
    if near(0.0) || near(360.0) {
        Some(Direction::Up)
    } else if near(90.0) {
        Some(Direction::Right)
    } else if near(180.0) {
        Some(Direction::Down)
    } else if near(270.0) {
        Some(Direction::Left)
    } else {
        None
    }
}

/// The gradient as pieces GPUI draws exactly, or `None` when it cannot be split: not running
/// along an axis, repeating, interpolated in a space GPUI's quad lacks, or with an end piece
/// shorter than its corner radii.
///
/// ```
/// use ohmy::domain::color::{ColorSpace, Rgba};
/// use ohmy::domain::fill::{ColorStop, ColorStops, LinearGradient, Repeat};
/// use ohmy::domain::geometry::{Rect, RoundedRect};
/// use ohmy::domain::split::linear_pieces;
///
/// let stop = |offset, color| ColorStop { offset, color };
/// let gradient = LinearGradient {
///     angle_degrees: 180.0,
///     stops: ColorStops::new(vec![
///         stop(0.0, Rgba::srgb(1.0, 0.0, 0.0, 1.0)),
///         stop(0.5, Rgba::srgb(0.0, 1.0, 0.0, 1.0)),
///         stop(1.0, Rgba::srgb(0.0, 0.0, 1.0, 1.0)),
///     ])
///     .unwrap(),
///     space: ColorSpace::Srgb,
///     repeat: Repeat::Clamp,
/// };
/// let box_ = RoundedRect::square(Rect::from_xywh(0.0, 0.0, 10.0, 100.0));
/// let pieces = linear_pieces(&gradient, &box_).unwrap();
/// assert_eq!(pieces.len(), 2);
/// assert_eq!(pieces[1].shape.rect, Rect::from_xywh(0.0, 50.0, 10.0, 50.0));
/// ```
#[must_use]
pub fn linear_pieces(gradient: &LinearGradient, shape: &RoundedRect) -> Option<Vec<LinearPiece>> {
    let dir = direction(gradient.angle_degrees)?;
    if gradient.repeat != Repeat::Clamp
        || !matches!(gradient.space, ColorSpace::Srgb | ColorSpace::Oklab)
        || !shape.radii.is_circular()
    {
        return None;
    }
    let rect = shape.rect;
    let length = match dir {
        Direction::Down | Direction::Up => rect.size.height.get(),
        Direction::Right | Direction::Left => rect.size.width.get(),
    };
    if !(length.is_finite() && length > 0.0) {
        return None;
    }
    let spans = spans(gradient.stops.as_slice(), length, gradient.space);
    let last = spans.len().checked_sub(1)?;
    let (start_radius, end_radius) = end_radii(shape.radii, dir);
    let mut pieces = Vec::with_capacity(spans.len());
    for (index, (from_s, to_s, from, to)) in spans.into_iter().enumerate() {
        let span = to_s - from_s;
        let mut radii = CornerRadii::ZERO;
        if index == 0 {
            if span + 1e-3 < start_radius {
                return None;
            }
            keep_start(&mut radii, shape.radii, dir);
        }
        if index == last {
            if span + 1e-3 < end_radius {
                return None;
            }
            keep_end(&mut radii, shape.radii, dir);
        }
        let piece_rect = place(rect, dir, length, from_s, to_s);
        pieces.push(LinearPiece {
            shape: RoundedRect::new(piece_rect, radii),
            from,
            to,
        });
    }
    Some(pieces)
}

/// The non-empty spans along the gradient line, as `(start, end, start colour, end colour)`
/// with positions clamped to `0..=length`.
fn spans(stops: &[ColorStop], length: f32, space: ColorSpace) -> Vec<(f32, f32, Rgba, Rgba)> {
    let mut out = Vec::new();
    let (Some(first), Some(last)) = (stops.first(), stops.last()) else {
        return out;
    };
    let at = |stop: &ColorStop| stop.offset * length;
    let start = at(first).clamp(0.0, length);
    if start > 0.0 {
        out.push((0.0, start, first.color, first.color));
    }
    for pair in stops.windows(2) {
        let [a, b] = pair else { continue };
        let (pa, pb) = (at(a), at(b));
        let (lo, hi) = (pa.max(0.0), pb.min(length));
        if hi - lo <= 1e-4 || pb - pa <= 1e-4 {
            continue;
        }
        let t = |p: f32| (p - pa) / (pb - pa);
        out.push((lo, hi, mix(a.color, b.color, t(lo), space), mix(a.color, b.color, t(hi), space)));
    }
    let end = at(last).clamp(0.0, length);
    if end < length {
        out.push((end, length, last.color, last.color));
    }
    out
}

/// Premultiplied interpolation in the gradient's space, as CSS Images 4 specifies.
fn mix(a: Rgba, b: Rgba, t: f32, space: ColorSpace) -> Rgba {
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let alpha = (b.a - a.a).mul_add(t, a.a);
    let lerp = |x: f32, y: f32| (y - x).mul_add(t, x);
    let unpremultiply = |v: f32| if alpha > 0.0 { v / alpha } else { 0.0 };
    if space == ColorSpace::Oklab {
        let (la, lb) = (a.to_oklab(), b.to_oklab());
        let mixed = Oklab {
            l: unpremultiply(lerp(la.l * a.a, lb.l * b.a)),
            a: unpremultiply(lerp(la.a * a.a, lb.a * b.a)),
            b: unpremultiply(lerp(la.b * a.a, lb.b * b.a)),
        };
        Rgba::from_oklab(mixed, alpha)
    } else {
        let (sa, sb) = (a.gamut_mapped_srgb(), b.gamut_mapped_srgb());
        Rgba::srgb(
            unpremultiply(lerp(sa.r * a.a, sb.r * b.a)),
            unpremultiply(lerp(sa.g * a.a, sb.g * b.a)),
            unpremultiply(lerp(sa.b * a.a, sb.b * b.a)),
            alpha,
        )
    }
}

/// The span `from..to` along the gradient line as a rect inside `rect`.
fn place(rect: Rect, dir: Direction, length: f32, from: f32, to: f32) -> Rect {
    let (x, y) = (rect.origin.x.get(), rect.origin.y.get());
    let (w, h) = (rect.size.width.get(), rect.size.height.get());
    let span = to - from;
    match dir {
        Direction::Down => Rect::from_xywh(x, y + from, w, span),
        Direction::Up => Rect::from_xywh(x, y + length - to, w, span),
        Direction::Right => Rect::from_xywh(x + from, y, span, h),
        Direction::Left => Rect::from_xywh(x + length - to, y, span, h),
    }
}

/// The longest radius on the start side and on the end side, along the gradient line.
fn end_radii(radii: CornerRadii, dir: Direction) -> (f32, f32) {
    let along = |r: Radius| match dir {
        Direction::Down | Direction::Up => r.y.get(),
        Direction::Right | Direction::Left => r.x.get(),
    };
    let top = along(radii.top_left).max(along(radii.top_right));
    let bottom = along(radii.bottom_left).max(along(radii.bottom_right));
    let left = along(radii.top_left).max(along(radii.bottom_left));
    let right = along(radii.top_right).max(along(radii.bottom_right));
    match dir {
        Direction::Down => (top, bottom),
        Direction::Up => (bottom, top),
        Direction::Right => (left, right),
        Direction::Left => (right, left),
    }
}

fn keep_start(radii: &mut CornerRadii, all: CornerRadii, dir: Direction) {
    match dir {
        Direction::Down => (radii.top_left, radii.top_right) = (all.top_left, all.top_right),
        Direction::Up => {
            (radii.bottom_left, radii.bottom_right) = (all.bottom_left, all.bottom_right);
        }
        Direction::Right => {
            (radii.top_left, radii.bottom_left) = (all.top_left, all.bottom_left);
        }
        Direction::Left => {
            (radii.top_right, radii.bottom_right) = (all.top_right, all.bottom_right);
        }
    }
}

fn keep_end(radii: &mut CornerRadii, all: CornerRadii, dir: Direction) {
    let opposite = match dir {
        Direction::Down => Direction::Up,
        Direction::Up => Direction::Down,
        Direction::Right => Direction::Left,
        Direction::Left => Direction::Right,
    };
    keep_start(radii, all, opposite);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::geometry::Px;
    use crate::domain::fill::ColorStops;

    const RED: Rgba = Rgba::srgb(1.0, 0.0, 0.0, 1.0);
    const GREEN: Rgba = Rgba::srgb(0.0, 1.0, 0.0, 1.0);
    const BLUE: Rgba = Rgba::srgb(0.0, 0.0, 1.0, 1.0);

    fn gradient(angle: f32, stops: &[(f32, Rgba)]) -> LinearGradient {
        let list = stops.iter().map(|(offset, color)| ColorStop { offset: *offset, color: *color }).collect();
        LinearGradient {
            angle_degrees: angle,
            stops: ColorStops::new(list).expect("ordered"),
            space: ColorSpace::Srgb,
            repeat: Repeat::Clamp,
        }
    }

    fn square(w: f32, h: f32) -> RoundedRect {
        RoundedRect::square(Rect::from_xywh(0.0, 0.0, w, h))
    }

    #[test]
    fn stops_inside_the_box_add_solid_ends() {
        let g = gradient(90.0, &[(0.25, RED), (0.5, GREEN), (0.75, BLUE)]);
        let pieces = linear_pieces(&g, &square(100.0, 10.0)).expect("splits");
        let rects: Vec<Rect> = pieces.iter().map(|p| p.shape.rect).collect();
        assert_eq!(
            rects,
            vec![
                Rect::from_xywh(0.0, 0.0, 25.0, 10.0),
                Rect::from_xywh(25.0, 0.0, 25.0, 10.0),
                Rect::from_xywh(50.0, 0.0, 25.0, 10.0),
                Rect::from_xywh(75.0, 0.0, 25.0, 10.0),
            ]
        );
        assert_eq!((pieces[0].from, pieces[0].to), (RED, RED));
        assert_eq!((pieces[3].from, pieces[3].to), (BLUE, BLUE));
    }

    #[test]
    fn upward_and_leftward_gradients_start_at_the_far_edge() {
        let g = gradient(0.0, &[(0.0, RED), (0.5, GREEN), (1.0, BLUE)]);
        let pieces = linear_pieces(&g, &square(10.0, 100.0)).expect("splits");
        assert_eq!(pieces[0].shape.rect, Rect::from_xywh(0.0, 50.0, 10.0, 50.0), "red at the bottom");
        assert_eq!(pieces[0].from, RED);
        let g = gradient(270.0, &[(0.0, RED), (0.5, GREEN), (1.0, BLUE)]);
        let pieces = linear_pieces(&g, &square(100.0, 10.0)).expect("splits");
        assert_eq!(pieces[0].shape.rect, Rect::from_xywh(50.0, 0.0, 50.0, 10.0), "red at the right");
    }

    #[test]
    fn stops_outside_the_box_are_cut_with_interpolated_colours() {
        let g = gradient(180.0, &[(-1.0, RED), (1.0, BLUE)]);
        let pieces = linear_pieces(&g, &square(10.0, 10.0)).expect("splits");
        assert_eq!(pieces.len(), 1);
        let mid = pieces[0].from.to_srgb();
        assert!((mid.r - 0.5).abs() < 1e-4 && (mid.b - 0.5).abs() < 1e-4, "{mid:?}");
    }

    #[test]
    fn hard_stops_make_no_empty_pieces() {
        let g = gradient(180.0, &[(0.0, RED), (0.5, RED), (0.5, BLUE), (1.0, BLUE)]);
        let pieces = linear_pieces(&g, &square(10.0, 10.0)).expect("splits");
        assert_eq!(pieces.len(), 2);
    }

    #[test]
    fn what_cannot_be_split_is_refused() {
        let stops = [(0.0, RED), (0.5, GREEN), (1.0, BLUE)];
        assert!(linear_pieces(&gradient(45.0, &stops), &square(10.0, 10.0)).is_none());
        let mut repeating = gradient(180.0, &stops);
        repeating.repeat = Repeat::Repeating;
        assert!(linear_pieces(&repeating, &square(10.0, 10.0)).is_none());
        let mut linear_light = gradient(180.0, &stops);
        linear_light.space = ColorSpace::LinearSrgb;
        assert!(linear_pieces(&linear_light, &square(10.0, 10.0)).is_none());
    }

    #[test]
    fn corner_radii_stay_on_end_pieces_long_enough_to_hold_them() {
        let rounded = |r: f32| {
            RoundedRect::new(Rect::from_xywh(0.0, 0.0, 10.0, 100.0), CornerRadii::uniform(Radius::circular(Px(r))))
        };
        let g = gradient(180.0, &[(0.0, RED), (0.5, GREEN), (1.0, BLUE)]);
        let pieces = linear_pieces(&g, &rounded(8.0)).expect("50 px ends hold 8 px radii");
        assert_eq!(pieces[0].shape.radii.top_left, Radius::circular(Px(8.0)));
        assert_eq!(pieces[0].shape.radii.bottom_left, Radius::ZERO);
        assert_eq!(pieces[1].shape.radii.bottom_right, Radius::circular(Px(8.0)));
        let tight = gradient(180.0, &[(0.0, RED), (0.05, GREEN), (1.0, BLUE)]);
        assert!(linear_pieces(&tight, &rounded(8.0)).is_none(), "a 5 px end cannot hold 8 px");
    }
}
