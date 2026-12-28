//! How Chrome lays dashes and dots out along a border, and whether GPUI's quad lays them out
//! the same way.
//!
//! Blink fits a whole number of dashes to each line: an open line (one side of a border with
//! square corners) starts and ends with a dash, a closed one (the centre line of a rounded
//! border) wraps around. Of the two dash counts nearest the ideal pattern, it keeps the one
//! whose gap is nearest the ideal gap (`StrokeData::SelectBestDashGap`).

use super::geometry::{Radius, RoundedRect};

/// The gap that fits dashes `dash` long along a line `length` long, closest to `gap`.
///
/// An open line starts and ends with a dash, so it has one gap fewer than dashes; a closed one
/// has as many. `None` when no positive gap fits (a degenerate line or pattern).
///
/// The line is measured in whole pixels, as Chrome measures it: Blink hands the dash pattern
/// the path length as an integer (`static_cast<int>(path.length())`).
///
/// ```
/// use sparklemotion::domain::dashes::dash_gap;
///
/// // A 116px side holds twelve 6px dashes with eleven 4px gaps between them.
/// assert_eq!(dash_gap(116.0, 6.0, 4.0, false), Some(4.0));
/// ```
#[must_use]
pub fn dash_gap(length: f32, dash: f32, gap: f32, closed: bool) -> Option<f32> {
    if !(length.is_finite() && dash > 0.0 && gap > 0.0) {
        return None;
    }
    // Chrome measures the path in whole pixels.
    let length = length.trunc();
    let available = if closed { length } else { length + gap };
    let fewer = (available / (dash + gap)).floor();
    let more = fewer + 1.0;
    let gaps = |dashes: f32| if closed { dashes } else { dashes - 1.0 };
    // With no gaps this is infinite or NaN, and the comparison below picks `more`.
    let fewer_gap = fewer.mul_add(-dash, length) / gaps(fewer);
    let more_gap = more.mul_add(-dash, length) / gaps(more);
    let pick = if more_gap <= 0.0 || (fewer_gap - gap).abs() < (more_gap - gap).abs() {
        fewer_gap
    } else {
        more_gap
    };
    (pick.is_finite() && pick > 0.0).then_some(pick)
}

/// How many dashes Chrome draws along a line, or `None` when it draws the line solid: an open
/// line with no room for more than two dashes.
///
/// ```
/// use sparklemotion::domain::dashes::dash_count;
///
/// assert_eq!(dash_count(116.0, 6.0, 4.0, false), Some(12));
/// assert_eq!(dash_count(12.0, 6.0, 4.0, false), None);
/// ```
#[must_use]
pub fn dash_count(length: f32, dash: f32, gap: f32, closed: bool) -> Option<u32> {
    // Chrome measures the path in whole pixels.
    let length = length.trunc();
    if !closed && length <= 2.0 * dash {
        return None;
    }
    let gap = dash_gap(length, dash, gap, closed)?;
    let ends = if closed { 0.0 } else { gap };
    whole(((length + ends) / (dash + gap)).round())
}

/// The length of a rounded rectangle's outline, as Chrome measures it.
///
/// Chrome measures the path it strokes with Skia, which flattens every corner into chords:
/// it splits a corner while the curve's middle is more than half a pixel off the chord
/// between the split's ends, and adds the chords up. The chords are shorter than the arc
/// they stand for, and Chrome measures the path in whole pixels, so the difference decides
/// where the dashes land: a border whose corners measure a pixel less fits a different
/// number of dashes.
///
/// The radii are taken as they are: fit them to the rectangle first.
///
/// ```
/// use sparklemotion::domain::dashes::outline_length;
/// use sparklemotion::domain::geometry::{CornerRadii, Px, Radius, Rect, RoundedRect};
///
/// let circle = RoundedRect::new(
///     Rect::from_xywh(0.0, 0.0, 20.0, 20.0),
///     CornerRadii::uniform(Radius::circular(Px(10.0))),
/// );
/// // Four corners of four chords each: 62.43px, under the circle's 62.83px.
/// assert!((outline_length(&circle) - 62.4270).abs() < 1e-3);
/// ```
#[must_use]
pub fn outline_length(shape: &RoundedRect) -> f32 {
    let (w, h) = (shape.rect.size.width.get(), shape.rect.size.height.get());
    let corners: f32 = shape
        .radii
        .all()
        .iter()
        .map(|r| corner_excess(*r))
        .sum();
    2.0f32.mul_add(w + h, corners)
}

/// A corner's measured length less the two straight lengths it replaces.
fn corner_excess(r: Radius) -> f32 {
    let (a, b) = (r.x.get().max(0.0), r.y.get().max(0.0));
    if a + b <= 0.0 {
        return 0.0;
    }
    corner_length(a, b) - a - b
}

/// How far a corner's curve may sit from the chord that stands for it: half a pixel, the
/// flatness Skia's measure allows before it splits the curve again.
const FLATNESS: f32 = 0.5;

/// The conic weight of a quarter ellipse: the cosine of half its angle.
const CONIC_WEIGHT: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// The largest t value Skia's measure works in: 2^30 less one.
const MAX_T: i64 = 0x3FFF_FFFF;

/// One over 2^30, the reciprocal of that largest t value, which rounds to 2^30.
const MAX_T_RECIPROCAL: f32 = f32::from_bits(0x3080_0000);

/// How many times Skia's measure may split a curve.
const MAX_DEPTH: u32 = 8;

/// A corner's quarter ellipse, as the conic Chrome measures it.
struct Quarter {
    /// Where the curve starts.
    start: (f32, f32),
    /// Where the tangents at the curve's ends meet: its control point.
    control: (f32, f32),
    /// Where the curve ends.
    end: (f32, f32),
}

impl Quarter {
    /// The curve's length as Chrome measures it: the chords of the curve, cut while the
    /// curve's middle is more than half a pixel off the chord between the cut's ends.
    fn length(&self) -> f32 {
        self.chords(0, MAX_T, self.start, self.end, 0)
    }

    /// The chords of the curve between the t values `from_t` and `to_t`, whose ends are
    /// at `from` and `to`.
    fn chords(
        &self,
        from_t: i64,
        to_t: i64,
        from: (f32, f32),
        to: (f32, f32),
        depth: u32,
    ) -> f32 {
        let half = (from_t + to_t) >> 1;
        let middle = self.at(half);
        if depth < MAX_DEPTH && ((to_t - from_t) >> 10) != 0 && too_curvy(from, middle, to) {
            return self.chords(from_t, half, from, middle, depth + 1)
                + self.chords(half, to_t, middle, to, depth + 1);
        }
        distance(from, to)
    }

    /// The curve's point at the t value `t`.
    fn at(&self, t: i64) -> (f32, f32) {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a t value below 2^30 is exact in f32"
        )]
        let t = t as f32 * MAX_T_RECIPROCAL;
        let rest = 1.0 - t;
        let control = 2.0 * t * rest * CONIC_WEIGHT;
        let denominator = t.mul_add(t, rest.mul_add(rest, control));
        let along = |start: f32, ctrl: f32, end: f32| {
            (t * t).mul_add(end, control.mul_add(ctrl, rest * rest * start)) / denominator
        };
        (
            along(self.start.0, self.control.0, self.end.0),
            along(self.start.1, self.control.1, self.end.1),
        )
    }
}

/// The length of a quarter ellipse as Chrome measures it.
fn corner_length(a: f32, b: f32) -> f32 {
    if !(a > 0.0 && b > 0.0) {
        return 0.0;
    }
    Quarter {
        start: (a, 0.0),
        control: (a, b),
        end: (0.0, b),
    }
    .length()
}

/// True when a curve's middle sits more than half a pixel off the chord from `from` to
/// `to`: the test Skia's measure uses to decide whether to split a curve further.
fn too_curvy(from: (f32, f32), middle: (f32, f32), to: (f32, f32)) -> bool {
    let chord_x = f32::midpoint(from.0, to.0);
    let chord_y = f32::midpoint(from.1, to.1);
    (middle.0 - chord_x).abs().max((middle.1 - chord_y).abs()) > FLATNESS
}

/// The distance between two points.
fn distance(from: (f32, f32), to: (f32, f32)) -> f32 {
    (to.0 - from.0).hypot(to.1 - from.1)
}

/// How many dashes GPUI's quad shader draws along a side of a border with square corners.
///
/// The side is `length` long and dashed for a border `width` wide: dashes two widths long, the
/// gaps stretched to fit, and the count of whole periods rounded down where Blink takes the
/// nearest.
#[must_use]
pub fn gpui_open_dash_count(length: f32, width: f32) -> Option<u32> {
    if !(length.is_finite() && width > 0.0) {
        return None;
    }
    // In dash periods of three widths, less the end dash of two.
    let periods = length / (3.0 * width) - 2.0 / 3.0;
    // Below one period the shader squeezes the gap between the two end dashes.
    let count = if periods >= 1.0 {
        periods.floor() + 1.0
    } else {
        2.0
    };
    whole(count)
}

/// How many dashes GPUI's quad shader draws around a border with rounded corners: the border's
/// outer edge, its corners as circular arcs of the outer radius, in periods of three widths
/// rounded down.
#[must_use]
pub fn gpui_closed_dash_count(shape: &RoundedRect, width: f32) -> Option<u32> {
    if width <= 0.0 {
        return None;
    }
    let (w, h) = (shape.rect.size.width.get(), shape.rect.size.height.get());
    // The shader takes one radius per corner and runs a quarter circle of it.
    let corners: f32 = shape
        .radii
        .all()
        .iter()
        .map(|r| {
            let r = r.x.get().max(0.0);
            (std::f32::consts::FRAC_PI_2 - 2.0) * r
        })
        .sum();
    let periods = (2.0f32.mul_add(w + h, corners) / (3.0 * width)).floor();
    if periods < 1.0 {
        return None;
    }
    whole(periods)
}

/// A count as a `u32`, when it is a finite count of at least one well inside the type.
fn whole(count: f32) -> Option<u32> {
    (count.is_finite() && (1.0..1.0e9).contains(&count)).then(|| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "checked finite, positive and below 1e9 above"
        )]
        let whole = count as u32;
        whole
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::geometry::{CornerRadii, Px, Rect};

    #[test]
    fn an_open_line_takes_the_gap_nearest_the_pattern() {
        // At 120px, 12 dashes leave gaps of 48/11 and 13 leave 42/12; 48/11 is nearer to 4.
        let gap = dash_gap(120.0, 6.0, 4.0, false).unwrap_or_default();
        assert!((gap - 48.0 / 11.0).abs() < 1e-4, "{gap}");
        assert_eq!(dash_count(120.0, 6.0, 4.0, false), Some(12));
    }

    #[test]
    fn a_closed_line_has_as_many_gaps_as_dashes() {
        assert_eq!(dash_gap(100.0, 6.0, 4.0, true), Some(4.0));
        assert_eq!(dash_count(100.0, 6.0, 4.0, true), Some(10));
        // 105px: ten dashes leave gaps of 4.5, eleven leave 39/11, which is nearer to 4.
        assert_eq!(dash_gap(105.0, 6.0, 4.0, true), Some(39.0 / 11.0));
        assert_eq!(dash_count(105.0, 6.0, 4.0, true), Some(11));
    }

    #[test]
    fn a_line_with_room_for_two_dashes_gets_them_and_a_shorter_one_is_solid() {
        assert_eq!(dash_gap(16.0, 6.0, 4.0, false), Some(4.0));
        assert_eq!(dash_count(16.0, 6.0, 4.0, false), Some(2));
        assert_eq!(dash_count(12.0, 6.0, 4.0, false), None);
        assert_eq!(dash_gap(f32::NAN, 6.0, 4.0, false), None);
        assert_eq!(dash_gap(100.0, 0.0, 4.0, false), None);
    }

    #[test]
    fn gpui_rounds_the_dash_count_down_where_chrome_takes_the_nearest() {
        // An 80px side of a 5px border: Chrome fits six 10px dashes with 4px gaps, GPUI five
        // with 7.5px gaps.
        assert_eq!(dash_count(80.0, 10.0, 5.0, false), Some(6));
        assert_eq!(gpui_open_dash_count(80.0, 5.0), Some(5));
        // A 116px side of a 3px border: both fit 13 dashes.
        assert_eq!(dash_count(116.0, 6.0, 3.0, false), Some(13));
        assert_eq!(gpui_open_dash_count(116.0, 3.0), Some(13));
    }

    #[test]
    fn gpui_measures_a_rounded_border_on_its_outer_edge() {
        let shape = RoundedRect::new(
            Rect::from_xywh(0.0, 0.0, 120.0, 80.0),
            CornerRadii::uniform(Radius::circular(Px(24.0))),
        );
        // 208px of straight sides and four quarter circles of 24px: 358.8px, 23 periods of 15.
        assert_eq!(gpui_closed_dash_count(&shape, 5.0), Some(23));
        assert_eq!(gpui_closed_dash_count(&shape, 0.0), None);
    }

    #[test]
    fn a_square_outline_is_its_perimeter() {
        let square = RoundedRect::new(
            Rect::from_xywh(0.0, 0.0, 20.0, 10.0),
            CornerRadii::default(),
        );
        assert!((outline_length(&square) - 60.0).abs() < f32::EPSILON);
        // An elliptical corner of 10 by 5 is measured as three chords: 11.99px.
        let radii = CornerRadii {
            top_left: Radius {
                x: Px(10.0),
                y: Px(5.0),
            },
            ..CornerRadii::default()
        };
        let oval = RoundedRect::new(square.rect, radii);
        let length = outline_length(&oval);
        assert!((length - (60.0 - 15.0 + 11.9895)).abs() < 1e-3, "{length}");
    }

    #[test]
    fn a_corner_is_measured_in_the_chords_chrome_measures_it_in() {
        // Chrome flattens a corner into chords, so a circle of 10px is 62.43px round, not the
        // 62.83px its arc measures. The difference is a whole pixel on a border, and it moves
        // every dash on it.
        let circle = RoundedRect::new(
            Rect::from_xywh(0.0, 0.0, 20.0, 20.0),
            CornerRadii::uniform(Radius::circular(Px(10.0))),
        );
        assert!((outline_length(&circle) - 62.4270).abs() < 1e-3);
        // A corner of 15px is four chords of 5.85px.
        assert!((corner_length(15.0, 15.0) - 23.4101).abs() < 1e-3);
        // A corner of 28px is eight chords, and loses less of its arc than one of 15px.
        assert!((corner_length(28.0, 28.0) - 43.9112).abs() < 1e-3);
    }
}
