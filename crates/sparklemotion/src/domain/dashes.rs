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
    if !closed && length <= 2.0 * dash {
        return None;
    }
    let gap = dash_gap(length, dash, gap, closed)?;
    let ends = if closed { 0.0 } else { gap };
    whole(((length + ends) / (dash + gap)).round())
}

/// The length of a rounded rectangle's outline.
///
/// The corners are measured as quarter ellipses (Ramanujan's approximation, within a hundredth
/// of a pixel at border sizes). The radii are taken as they are: fit them to the rectangle
/// first.
///
/// ```
/// use sparklemotion::domain::dashes::outline_length;
/// use sparklemotion::domain::geometry::{CornerRadii, Px, Radius, Rect, RoundedRect};
///
/// let circle = RoundedRect::new(
///     Rect::from_xywh(0.0, 0.0, 20.0, 20.0),
///     CornerRadii::uniform(Radius::circular(Px(10.0))),
/// );
/// assert!((outline_length(&circle) - std::f32::consts::TAU * 10.0).abs() < 1e-3);
/// ```
#[must_use]
pub fn outline_length(shape: &RoundedRect) -> f32 {
    let (w, h) = (shape.rect.size.width.get(), shape.rect.size.height.get());
    let corners: f32 = shape.radii.all().iter().map(|r| arc_excess(*r)).sum();
    2.0f32.mul_add(w + h, corners)
}

/// A quarter ellipse's length less the two straight lengths it replaces.
fn arc_excess(r: Radius) -> f32 {
    let (a, b) = (r.x.get().max(0.0), r.y.get().max(0.0));
    if a + b <= 0.0 {
        return 0.0;
    }
    let k = ((a - b) / (a + b)).powi(2);
    let ellipse =
        std::f32::consts::PI * (a + b) * (1.0 + 3.0 * k / (10.0 + 3.0f32.mul_add(-k, 4.0).sqrt()));
    ellipse / 4.0 - a - b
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
        // An elliptical corner of 10 by 5 runs about 12.11px.
        let radii = CornerRadii {
            top_left: Radius {
                x: Px(10.0),
                y: Px(5.0),
            },
            ..CornerRadii::default()
        };
        let oval = RoundedRect::new(square.rect, radii);
        let length = outline_length(&oval);
        assert!((length - (60.0 - 15.0 + 12.1106)).abs() < 1e-2, "{length}");
    }
}
