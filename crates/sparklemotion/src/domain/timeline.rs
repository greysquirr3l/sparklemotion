//! Scroll-driven animation timelines: how far an animation is, from a scroll offset rather than
//! a clock.
//!
//! A scroll progress timeline (`scroll()`, `scroll-timeline-name`) runs from no scroll to the
//! end of its scroller's range. A view progress timeline (`view()`, `view-timeline-name`)
//! follows a subject element through its scroller's scrollport, with named ranges (`cover`,
//! `contain`, `entry`, `exit`, `entry-crossing`, `exit-crossing`). `animation-range` picks the
//! part of the timeline the animation runs over. Everything here is a pure function of offsets
//! and sizes along one axis, in CSS pixels.

/// A length-percentage along a timeline range: a fraction of the range plus pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RangeOffset {
    /// The fraction of the range, 1 for `100%`.
    pub fraction: f64,
    /// Pixels added after the fraction.
    pub px: f64,
}

impl RangeOffset {
    /// `0%`.
    pub const START: Self = Self {
        fraction: 0.0,
        px: 0.0,
    };
    /// `100%`.
    pub const END: Self = Self {
        fraction: 1.0,
        px: 0.0,
    };

    /// A pixel offset.
    #[must_use]
    pub const fn px(px: f64) -> Self {
        Self { fraction: 0.0, px }
    }

    /// A percentage, `50.0` for `50%`.
    #[must_use]
    pub fn percent(percent: f64) -> Self {
        Self {
            fraction: percent / 100.0,
            px: 0.0,
        }
    }
}

/// A named range of a view progress timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeName {
    /// From the subject's start edge entering the scrollport to its end edge leaving it.
    Cover,
    /// While the subject is wholly inside the scrollport, or the scrollport wholly inside it.
    Contain,
    /// From `cover 0%` to `contain 0%`: the subject coming in.
    Entry,
    /// From `contain 100%` to `cover 100%`: the subject going out.
    Exit,
    /// From `cover 0%` until the subject's end edge has come in.
    EntryCrossing,
    /// From the subject's start edge reaching the far end until it has left.
    ExitCrossing,
}

/// One end of an `animation-range`: a named range (view timelines only) and an offset in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RangeEdge {
    /// The named range; `None` measures in the whole timeline (`cover` for a view timeline).
    pub name: Option<RangeName>,
    /// Where in that range.
    pub offset: RangeOffset,
}

impl RangeEdge {
    /// `normal` as the start of a range.
    pub const NORMAL_START: Self = Self {
        name: None,
        offset: RangeOffset::START,
    };
    /// `normal` as the end of a range.
    pub const NORMAL_END: Self = Self {
        name: None,
        offset: RangeOffset::END,
    };
}

/// A timeline, measured along its axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Timeline {
    /// A scroll progress timeline: the scroller's range is 0 to `max`.
    Scroll {
        /// How far the scroller can scroll, at least 0.
        max: f64,
    },
    /// A view progress timeline.
    View {
        /// Where the subject's border box starts, in the scroller's content, measured from the
        /// start of the scrollport with no scroll and less the start inset.
        subject_start: f64,
        /// The subject's border box size.
        subject_size: f64,
        /// The scrollport size, less both insets.
        port_size: f64,
    },
}

/// The scroll offsets a range runs between.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    /// The offset at 0%.
    pub start: f64,
    /// The offset at 100%.
    pub end: f64,
}

impl Span {
    fn at(self, offset: RangeOffset) -> f64 {
        (self.end - self.start).mul_add(offset.fraction, self.start) + offset.px
    }
}

impl Timeline {
    /// The scroll offsets a named range covers; for a scroll timeline every name is the whole
    /// range.
    #[must_use]
    pub fn span(self, name: Option<RangeName>) -> Span {
        match self {
            Self::Scroll { max } => Span {
                start: 0.0,
                end: max.max(0.0),
            },
            Self::View {
                subject_start: s,
                subject_size: h,
                port_size: p,
            } => {
                let (h, p) = (h.max(0.0), p.max(0.0));
                let cover = Span {
                    start: s - p,
                    end: s + h,
                };
                let contain = Span {
                    start: s - p + h.min(p),
                    end: s + (h - p).max(0.0),
                };
                match name.unwrap_or(RangeName::Cover) {
                    RangeName::Cover => cover,
                    RangeName::Contain => contain,
                    RangeName::Entry => Span {
                        start: cover.start,
                        end: contain.start,
                    },
                    RangeName::Exit => Span {
                        start: contain.end,
                        end: cover.end,
                    },
                    RangeName::EntryCrossing => Span {
                        start: cover.start,
                        end: cover.start + h,
                    },
                    RangeName::ExitCrossing => Span {
                        start: s,
                        end: cover.end,
                    },
                }
            }
        }
    }

    /// The scroll offset an edge of `animation-range` falls at.
    #[must_use]
    pub fn offset_of(self, edge: RangeEdge) -> f64 {
        self.span(edge.name).at(edge.offset)
    }

    /// How far through `start..end` the scroller is at `offset`: 0 at the start, 1 at the end,
    /// and beyond either outside them, for the animation's fill to decide. `None` when the
    /// range is empty or reversed, where the animation is inactive.
    ///
    /// ```
    /// use sparklemotion::domain::timeline::{RangeEdge, RangeOffset, Timeline};
    ///
    /// // `animation-range: 0 100px` on a scroller that can scroll 400px.
    /// let timeline = Timeline::Scroll { max: 400.0 };
    /// let start = RangeEdge { name: None, offset: RangeOffset::px(0.0) };
    /// let end = RangeEdge { name: None, offset: RangeOffset::px(100.0) };
    /// assert_eq!(timeline.progress(50.0, start, end), Some(0.5));
    /// assert_eq!(timeline.progress(200.0, start, end), Some(2.0));
    /// ```
    #[must_use]
    pub fn progress(self, offset: f64, start: RangeEdge, end: RangeEdge) -> Option<f64> {
        let from = self.offset_of(start);
        let to = self.offset_of(end);
        let length = to - from;
        (length > 0.0 && length.is_finite()).then(|| (offset - from) / length)
    }
}

/// Where `progress` falls among keyframe offsets `stops` (sorted, each in 0..=1).
///
/// Returns the indices of the keyframes on either side and how far between them, 0..=1. Before
/// the first stop or after the last, both indices are that stop. `None` when there are no stops.
///
/// ```
/// use sparklemotion::domain::timeline::keyframe_interval;
///
/// assert_eq!(keyframe_interval(&[0.0, 0.5, 1.0], 0.75), Some((1, 2, 0.5)));
/// assert_eq!(keyframe_interval(&[0.25], 0.0), Some((0, 0, 0.0)));
/// ```
#[must_use]
pub fn keyframe_interval(stops: &[f64], progress: f64) -> Option<(usize, usize, f64)> {
    let last = stops.len().checked_sub(1)?;
    let first = *stops.first()?;
    if progress <= first {
        return Some((0, 0, 0.0));
    }
    let after = stops.partition_point(|s| *s <= progress);
    if after > last {
        return Some((last, last, 0.0));
    }
    let from = after.saturating_sub(1);
    let (a, b) = (*stops.get(from)?, *stops.get(after)?);
    let t = if b > a { (progress - a) / (b - a) } else { 0.0 };
    Some((from, after, t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const fn view(subject_start: f64, subject_size: f64, port_size: f64) -> Timeline {
        Timeline::View {
            subject_start,
            subject_size,
            port_size,
        }
    }

    fn span(timeline: Timeline, name: RangeName) -> (f64, f64) {
        let s = timeline.span(Some(name));
        (s.start, s.end)
    }

    #[test]
    fn named_ranges_of_a_subject_smaller_than_the_scrollport() {
        // A 100px subject 1000px down a 400px scrollport.
        let t = view(1000.0, 100.0, 400.0);
        assert_eq!(span(t, RangeName::Cover), (600.0, 1100.0));
        assert_eq!(span(t, RangeName::Contain), (700.0, 1000.0));
        assert_eq!(span(t, RangeName::Entry), (600.0, 700.0));
        assert_eq!(span(t, RangeName::Exit), (1000.0, 1100.0));
        assert_eq!(span(t, RangeName::EntryCrossing), (600.0, 700.0));
        assert_eq!(span(t, RangeName::ExitCrossing), (1000.0, 1100.0));
    }

    #[test]
    fn named_ranges_of_a_subject_larger_than_the_scrollport() {
        let t = view(1000.0, 600.0, 400.0);
        assert_eq!(span(t, RangeName::Contain), (1000.0, 1200.0));
        assert_eq!(span(t, RangeName::Entry), (600.0, 1000.0));
        assert_eq!(span(t, RangeName::Exit), (1200.0, 1600.0));
        assert_eq!(span(t, RangeName::EntryCrossing), (600.0, 1200.0));
    }

    #[test]
    fn a_range_with_names_and_offsets() {
        // `animation-range: entry 0% cover 40%`.
        let t = view(1000.0, 100.0, 400.0);
        let start = RangeEdge {
            name: Some(RangeName::Entry),
            offset: RangeOffset::START,
        };
        let end = RangeEdge {
            name: Some(RangeName::Cover),
            offset: RangeOffset::percent(40.0),
        };
        assert_eq!(t.offset_of(end), 800.0);
        assert_eq!(t.progress(700.0, start, end), Some(0.5));
        assert_eq!(
            t.progress(700.0, end, start),
            None,
            "a reversed range is inactive"
        );
    }

    #[test]
    fn the_whole_scroll_range_by_default() {
        let t = Timeline::Scroll { max: 300.0 };
        assert_eq!(
            t.progress(75.0, RangeEdge::NORMAL_START, RangeEdge::NORMAL_END),
            Some(0.25)
        );
        assert_eq!(
            Timeline::Scroll { max: 0.0 }.progress(
                0.0,
                RangeEdge::NORMAL_START,
                RangeEdge::NORMAL_END
            ),
            None,
            "nothing to scroll"
        );
    }

    #[test]
    fn keyframe_intervals_at_and_between_stops() {
        let stops = [0.0, 0.25, 1.0];
        assert_eq!(keyframe_interval(&stops, 0.0), Some((0, 0, 0.0)));
        assert_eq!(keyframe_interval(&stops, 0.25), Some((1, 2, 0.0)));
        assert_eq!(keyframe_interval(&stops, 0.625), Some((1, 2, 0.5)));
        assert_eq!(keyframe_interval(&stops, 1.0), Some((2, 2, 0.0)));
        assert_eq!(keyframe_interval(&[], 0.5), None);
    }

    proptest! {
        #[test]
        fn named_ranges_nest_inside_cover(
            s in -2000.0f64..2000.0, h in 0.0f64..1500.0, p in 1.0f64..1500.0,
        ) {
            let t = view(s, h, p);
            let cover = t.span(Some(RangeName::Cover));
            for name in [
                RangeName::Contain, RangeName::Entry, RangeName::Exit,
                RangeName::EntryCrossing, RangeName::ExitCrossing,
            ] {
                let inner = t.span(Some(name));
                prop_assert!(inner.start >= cover.start - 1e-9);
                prop_assert!(inner.end <= cover.end + 1e-9);
                prop_assert!(inner.start <= inner.end + 1e-9);
            }
        }

        #[test]
        fn progress_rises_with_the_offset(
            max in 1.0f64..5000.0, a in 0.0f64..5000.0, b in 0.0f64..5000.0,
        ) {
            let t = Timeline::Scroll { max };
            let p = |o| t.progress(o, RangeEdge::NORMAL_START, RangeEdge::NORMAL_END);
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            prop_assert!(p(lo) <= p(hi));
        }

        #[test]
        fn a_keyframe_interval_brackets_the_progress(
            mut stops in proptest::collection::vec(0.0f64..=1.0, 1..6), progress in 0.0f64..=1.0,
        ) {
            stops.sort_by(f64::total_cmp);
            let (from, to, t) = keyframe_interval(&stops, progress).expect("stops");
            prop_assert!(from <= to && to < stops.len());
            prop_assert!((0.0..=1.0).contains(&t));
        }
    }
}
