//! Reads the values of the animation and timeline properties into domain types: computed values
//! the engine serialised (`animation-timeline`, `animation-fill-mode`) and the values the shim
//! moved to `--sparklemotion-*` as written (`animation-range`, `scroll-timeline-name`). Anything this
//! does not understand reads as the property's initial value.

use crate::domain::animation::{Direction, Easing, Fill, StepPosition};
use crate::domain::timeline::{RangeEdge, RangeName, RangeOffset};

/// The axis a timeline runs along; `block` and `inline` as in horizontal writing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::adapters::secondary::engine) enum Axis {
    /// `block` or `y`.
    Vertical,
    /// `inline` or `x`.
    Horizontal,
}

/// Which scroller an anonymous `scroll()` timeline follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::adapters::secondary::engine) enum Scroller {
    /// `nearest`: the nearest ancestor that scrolls.
    Nearest,
    /// `root`: the document.
    Root,
    /// `self`: the element itself.
    Own,
}

/// `view-timeline-inset`: how far in from each end of the scrollport the view runs.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(in crate::adapters::secondary::engine) struct Inset {
    /// From the start; a fraction is of the scrollport.
    pub(in crate::adapters::secondary::engine) start: RangeOffset,
    /// From the end.
    pub(in crate::adapters::secondary::engine) end: RangeOffset,
}

/// What `animation-timeline` names.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::adapters::secondary::engine) enum TimelineRef {
    /// A timeline declared by `scroll-timeline-name` or `view-timeline-name`.
    Named(String),
    /// `scroll()`.
    Scroll { scroller: Scroller, axis: Axis },
    /// `view()`.
    View { axis: Axis, inset: Inset },
}

/// The first item of a comma-separated list, ignoring commas inside parentheses.
pub(in crate::adapters::secondary::engine) fn first(list: &str) -> &str {
    let mut depth = 0_usize;
    for (i, c) in list.char_indices() {
        match c {
            '(' => depth = depth.saturating_add(1),
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => return list.get(..i).unwrap_or(list).trim(),
            _ => {}
        }
    }
    list.trim()
}

/// The names of a `scroll-timeline-name`, `view-timeline-name` or `timeline-scope` list.
pub(in crate::adapters::secondary::engine) fn names(value: &str) -> Vec<&str> {
    value
        .split(',')
        .map(str::trim)
        .filter(|n| n.starts_with("--"))
        .collect()
}

/// `block`, `inline`, `x` or `y`; anything else is `block`.
pub(in crate::adapters::secondary::engine) fn axis(value: &str) -> Axis {
    match value.trim() {
        "inline" | "x" => Axis::Horizontal,
        _ => Axis::Vertical,
    }
}

/// A `scroll-timeline` or `view-timeline` shorthand: each item's name and axis.
pub(in crate::adapters::secondary::engine) fn shorthand(value: &str) -> Vec<(&str, Axis)> {
    value
        .split(',')
        .filter_map(|item| {
            let mut words = item.split_whitespace();
            let name = words.next().filter(|n| n.starts_with("--"))?;
            Some((name, axis(words.next().unwrap_or("block"))))
        })
        .collect()
}

fn function<'a>(value: &'a str, name: &str) -> Option<&'a str> {
    value
        .strip_prefix(name)?
        .trim_start()
        .strip_prefix('(')?
        .strip_suffix(')')
}

/// The first timeline `animation-timeline` names; `None` for `auto` and `none`, which leave the
/// animation to the clock or switch it off.
pub(in crate::adapters::secondary::engine) fn timeline(value: &str) -> Option<TimelineRef> {
    let value = first(value);
    if value.starts_with("--") {
        return Some(TimelineRef::Named(value.to_owned()));
    }
    if let Some(args) = function(value, "scroll") {
        let mut scroller = Scroller::Nearest;
        let mut axis_word = "block";
        for word in args.split_whitespace() {
            match word {
                "root" => scroller = Scroller::Root,
                "self" => scroller = Scroller::Own,
                "nearest" => scroller = Scroller::Nearest,
                other => axis_word = other,
            }
        }
        return Some(TimelineRef::Scroll {
            scroller,
            axis: axis(axis_word),
        });
    }
    let args = function(value, "view")?;
    let mut axis_word = "block";
    let mut insets = Vec::new();
    for word in args.split_whitespace() {
        match word {
            "block" | "inline" | "x" | "y" => axis_word = word,
            other => insets.push(inset_part(other)),
        }
    }
    Some(TimelineRef::View {
        axis: axis(axis_word),
        inset: inset_of(&insets),
    })
}

/// `view-timeline-inset` as written: one or two of `auto` or a length-percentage.
pub(in crate::adapters::secondary::engine) fn inset(value: &str) -> Inset {
    let parts: Vec<RangeOffset> = value.split_whitespace().map(inset_part).collect();
    inset_of(&parts)
}

fn inset_part(word: &str) -> RangeOffset {
    offset(word).unwrap_or_default()
}

fn inset_of(parts: &[RangeOffset]) -> Inset {
    let start = parts.first().copied().unwrap_or_default();
    Inset {
        start,
        end: parts.get(1).copied().unwrap_or(start),
    }
}

/// A length-percentage: `0`, pixels or a percentage.
pub(in crate::adapters::secondary::engine) fn offset(word: &str) -> Option<RangeOffset> {
    let word = word.trim();
    if let Some(percent) = word.strip_suffix('%') {
        return percent.parse().ok().map(RangeOffset::percent);
    }
    if let Some(px) = word.strip_suffix("px") {
        return px.parse().ok().map(RangeOffset::px);
    }
    (word.parse::<f64>().ok() == Some(0.0)).then_some(RangeOffset::START)
}

fn range_name(word: &str) -> Option<RangeName> {
    Some(match word {
        "cover" => RangeName::Cover,
        "contain" => RangeName::Contain,
        "entry" => RangeName::Entry,
        "exit" => RangeName::Exit,
        "entry-crossing" => RangeName::EntryCrossing,
        "exit-crossing" => RangeName::ExitCrossing,
        _ => return None,
    })
}

/// Reads one edge from the front of `words`: `normal`, a length-percentage, or a range name
/// with an optional length-percentage (`default` when it has none).
fn edge(
    words: &mut std::iter::Peekable<std::str::SplitWhitespace<'_>>,
    default: RangeOffset,
) -> Option<RangeEdge> {
    let word = *words.peek()?;
    if word == "normal" {
        words.next();
        return Some(RangeEdge {
            name: None,
            offset: default,
        });
    }
    if let Some(name) = range_name(word) {
        words.next();
        let offset = words.peek().and_then(|w| offset(w));
        if offset.is_some() {
            words.next();
        }
        return Some(RangeEdge {
            name: Some(name),
            offset: offset.unwrap_or(default),
        });
    }
    let offset = offset(word)?;
    words.next();
    Some(RangeEdge { name: None, offset })
}

/// `animation-range`: its start and end. A lone range name covers that range; a lone
/// length-percentage starts there and ends at `normal`.
pub(in crate::adapters::secondary::engine) fn range(value: &str) -> (RangeEdge, RangeEdge) {
    let mut words = first(value).split_whitespace().peekable();
    let Some(start) = edge(&mut words, RangeOffset::START) else {
        return (RangeEdge::NORMAL_START, RangeEdge::NORMAL_END);
    };
    let end = edge(&mut words, RangeOffset::END).unwrap_or(RangeEdge {
        name: start.name,
        offset: RangeOffset::END,
    });
    (start, end)
}

/// The first `animation-timing-function`.
pub(in crate::adapters::secondary::engine) fn easing(value: &str) -> Easing {
    let value = first(value);
    match value {
        "ease" => return Easing::EASE,
        "ease-in" => return Easing::EASE_IN,
        "ease-out" => return Easing::EASE_OUT,
        "ease-in-out" => return Easing::EASE_IN_OUT,
        "step-start" => {
            return Easing::Steps {
                count: 1,
                position: StepPosition::JumpStart,
            };
        }
        "step-end" => {
            return Easing::Steps {
                count: 1,
                position: StepPosition::JumpEnd,
            };
        }
        _ => {}
    }
    if let Some(args) = function(value, "cubic-bezier") {
        let n: Vec<f64> = args
            .split(',')
            .filter_map(|a| a.trim().parse().ok())
            .collect();
        if let [x1, y1, x2, y2] = n[..] {
            return Easing::CubicBezier { x1, y1, x2, y2 };
        }
    }
    if let Some(args) = function(value, "steps") {
        let mut parts = args.split(',').map(str::trim);
        let count = parts.next().and_then(|c| c.parse().ok()).unwrap_or(1);
        let position = match parts.next() {
            Some("jump-start" | "start") => StepPosition::JumpStart,
            Some("jump-none") => StepPosition::JumpNone,
            Some("jump-both") => StepPosition::JumpBoth,
            _ => StepPosition::JumpEnd,
        };
        return Easing::Steps { count, position };
    }
    Easing::Linear
}

/// The first `animation-fill-mode`.
pub(in crate::adapters::secondary::engine) fn fill(value: &str) -> Fill {
    match first(value) {
        "forwards" => Fill::Forwards,
        "backwards" => Fill::Backwards,
        "both" => Fill::Both,
        _ => Fill::None,
    }
}

/// The first `animation-direction`.
pub(in crate::adapters::secondary::engine) fn direction(value: &str) -> Direction {
    match first(value) {
        "reverse" => Direction::Reverse,
        "alternate" => Direction::Alternate,
        "alternate-reverse" => Direction::AlternateReverse,
        _ => Direction::Normal,
    }
}

/// The first `animation-iteration-count`.
pub(in crate::adapters::secondary::engine) fn iterations(value: &str) -> f64 {
    match first(value) {
        "infinite" => f64::INFINITY,
        n => n.parse().ok().filter(|n: &f64| *n >= 0.0).unwrap_or(1.0),
    }
}

/// The offsets a keyframe selector list names: `from`, `to`, percentages. Others are left out.
pub(in crate::adapters::secondary::engine) fn keyframe_offsets(selector: &str) -> Vec<f64> {
    selector
        .split(',')
        .filter_map(|s| match s.trim() {
            "from" => Some(0.0),
            "to" => Some(1.0),
            other => other
                .strip_suffix('%')
                .and_then(|p| p.trim().parse::<f64>().ok())
                .filter(|p| (0.0..=100.0).contains(p))
                .map(|p| p / 100.0),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timelines_named_and_anonymous() {
        assert_eq!(timeline("auto"), None);
        assert_eq!(
            timeline("--page, auto"),
            Some(TimelineRef::Named("--page".into()))
        );
        assert_eq!(
            timeline("scroll(root inline)"),
            Some(TimelineRef::Scroll {
                scroller: Scroller::Root,
                axis: Axis::Horizontal
            })
        );
        assert_eq!(
            timeline("view(block 10px auto)"),
            Some(TimelineRef::View {
                axis: Axis::Vertical,
                inset: Inset {
                    start: RangeOffset::px(10.0),
                    end: RangeOffset::START
                }
            })
        );
    }

    #[test]
    fn ranges_with_names_offsets_and_defaults() {
        let px = |n| RangeEdge {
            name: None,
            offset: RangeOffset::px(n),
        };
        assert_eq!(range("0 100px"), (px(0.0), px(100.0)));
        assert_eq!(
            range("normal"),
            (RangeEdge::NORMAL_START, RangeEdge::NORMAL_END)
        );
        let (start, end) = range("entry 10% cover 40%");
        assert_eq!(start.name, Some(RangeName::Entry));
        assert_eq!(end.offset, RangeOffset::percent(40.0));
        let (start, end) = range("contain");
        assert_eq!(
            (start.name, end.name),
            (Some(RangeName::Contain), Some(RangeName::Contain))
        );
        assert_eq!(
            (start.offset, end.offset),
            (RangeOffset::START, RangeOffset::END)
        );
        assert_eq!(range("50px").1, RangeEdge::NORMAL_END);
    }

    #[test]
    fn timing_values() {
        assert_eq!(
            easing("cubic-bezier(0.1, 0.7, 0.9, 0.2)"),
            Easing::CubicBezier {
                x1: 0.1,
                y1: 0.7,
                x2: 0.9,
                y2: 0.2
            }
        );
        assert_eq!(
            easing("steps(4)"),
            Easing::Steps {
                count: 4,
                position: StepPosition::JumpEnd
            }
        );
        assert_eq!(fill("both, none"), Fill::Both);
        assert_eq!(iterations("infinite"), f64::INFINITY);
        assert_eq!(keyframe_offsets("from, 50%, to, bogus"), [0.0, 0.5, 1.0]);
        assert_eq!(
            shorthand("--a inline, --b"),
            [("--a", Axis::Horizontal), ("--b", Axis::Vertical)]
        );
    }
}
