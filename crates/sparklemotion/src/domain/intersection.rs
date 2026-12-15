//! Intersection observation: how much of a target shows inside a root, and which threshold
//! that crosses.
//!
//! Pure functions of rectangles already in one coordinate space (the viewport, after scrolling),
//! so observers are evaluated after layout and after scrolls, not every frame.

use super::geometry::Rect;

/// Margins that grow (positive) or shrink (negative) the root before intersecting, as CSS
/// `rootMargin`: top, right, bottom, left in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RootMargin {
    /// Top.
    pub top: f32,
    /// Right.
    pub right: f32,
    /// Bottom.
    pub bottom: f32,
    /// Left.
    pub left: f32,
}

/// Whether a target intersects its root and how much of it does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Intersection {
    /// The target touches the root, even with no area (an empty target on its edge counts).
    pub is_intersecting: bool,
    /// The share of the target's area inside the root, 0 to 1.
    pub ratio: f32,
}

/// `root` grown by `margin`.
#[must_use]
pub fn with_margin(root: Rect, margin: RootMargin) -> Rect {
    Rect::from_xywh(
        root.origin.x.0 - margin.left,
        root.origin.y.0 - margin.top,
        (root.size.width.0 + margin.left + margin.right).max(0.0),
        (root.size.height.0 + margin.top + margin.bottom).max(0.0),
    )
}

/// How `target` intersects `root` (both in the same coordinates, root already with its margin).
///
/// ```
/// use sparklemotion::domain::geometry::Rect;
/// use sparklemotion::domain::intersection::intersect;
///
/// let root = Rect::from_xywh(0.0, 0.0, 100.0, 100.0);
/// let half = intersect(Rect::from_xywh(0.0, 50.0, 100.0, 100.0), root);
/// assert!(half.is_intersecting);
/// assert!((half.ratio - 0.5).abs() < 1e-6);
/// ```
#[must_use]
pub fn intersect(target: Rect, root: Rect) -> Intersection {
    let left = target.origin.x.0.max(root.origin.x.0);
    let top = target.origin.y.0.max(root.origin.y.0);
    let right = target.right().0.min(root.right().0);
    let bottom = target.bottom().0.min(root.bottom().0);
    let touching = right >= left && bottom >= top;
    if !touching {
        return Intersection {
            is_intersecting: false,
            ratio: 0.0,
        };
    }
    let area = target.size.width.0 * target.size.height.0;
    let ratio = if area > 0.0 {
        ((right - left) * (bottom - top) / area).clamp(0.0, 1.0)
    } else {
        1.0
    };
    Intersection {
        is_intersecting: true,
        ratio,
    }
}

/// Which band of `thresholds` (sorted ascending) an intersection falls in.
///
/// The band is the number of thresholds it has reached. An observer reports when the band changes. A non-intersecting
/// target is band 0 whatever its ratio.
#[must_use]
pub fn band(thresholds: &[f32], intersection: Intersection) -> usize {
    if !intersection.is_intersecting {
        return 0;
    }
    thresholds
        .iter()
        .filter(|t| intersection.ratio >= **t)
        .count()
        .max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn outside_is_zero_and_an_empty_target_on_the_edge_intersects() {
        let root = Rect::from_xywh(0.0, 0.0, 100.0, 100.0);
        assert!(!intersect(Rect::from_xywh(0.0, 200.0, 10.0, 10.0), root).is_intersecting);
        let edge = intersect(Rect::from_xywh(0.0, 100.0, 10.0, 0.0), root);
        assert!(edge.is_intersecting);
        assert!((edge.ratio - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn a_margin_grows_the_root() {
        let root = with_margin(
            Rect::from_xywh(0.0, 0.0, 100.0, 100.0),
            RootMargin {
                bottom: 50.0,
                ..RootMargin::default()
            },
        );
        assert!(intersect(Rect::from_xywh(0.0, 120.0, 10.0, 10.0), root).is_intersecting);
    }

    #[test]
    fn bands_count_the_thresholds_reached() {
        let t = [0.0, 0.5, 1.0];
        let at = |ratio| Intersection {
            is_intersecting: true,
            ratio,
        };
        assert_eq!(band(&t, at(0.2)), 1);
        assert_eq!(band(&t, at(0.5)), 2);
        assert_eq!(band(&t, at(1.0)), 3);
        let out = Intersection {
            is_intersecting: false,
            ratio: 0.0,
        };
        assert_eq!(band(&t, out), 0);
    }

    proptest! {
        #[test]
        fn the_ratio_stays_in_range(
            x in -200.0_f32..200.0, y in -200.0_f32..200.0,
            w in 0.0_f32..300.0, h in 0.0_f32..300.0,
        ) {
            let got = intersect(Rect::from_xywh(x, y, w, h), Rect::from_xywh(0.0, 0.0, 100.0, 100.0));
            prop_assert!((0.0..=1.0).contains(&got.ratio));
            prop_assert!(got.is_intersecting || got.ratio == 0.0);
        }
    }
}
