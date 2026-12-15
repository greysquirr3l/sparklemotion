//! Scroll-driven animations: `animation-timeline: scroll()`, `view()`, or a timeline named by
//! `scroll-timeline-name` or `view-timeline-name` (hoisted by `timeline-scope`), over the part
//! of it `animation-range` picks.
//!
//! The engine parses `animation-timeline` but cannot run it: Stylo skips an animation whose
//! duration is `auto` and has no scroll timelines. So Sparklemotion finds the elements that ask for one,
//! works out from their scroller's offset how far each animation is (`domain::timeline`, then
//! the animation's fill, direction and easing in `domain::animation`), and writes the values
//! its `@keyframes` give there as inline style overrides before the cascade. A value between
//! two keyframes is written as `calc()` or `color-mix()` for the engine to compute, so the end
//! states are the keyframes' own values.
//!
//! Limits: one animation per element, the first whose timeline is not `auto`; the value under
//! an implicit `from` or `to` keyframe is read when the animation first writes the property and
//! kept while it runs; per-keyframe timing functions are not applied; an inline style the page
//! set on an animated property is replaced while the animation runs and removed after.

pub(super) mod parse;
pub(super) mod values;

use std::collections::BTreeMap;

use style::stylesheets::UrlExtraData;

use crate::domain::animation::Timing;
use crate::domain::ids::NodeId;
use crate::domain::timeline::{RangeEdge, RangeOffset, Timeline, keyframe_interval};

use super::document::EngineDocument;
use super::error::EngineError;
use super::query::blitz_id;
use parse::{Axis, Inset, Scroller, TimelineRef};

/// The style overrides written for scroll-driven animations.
#[derive(Debug, Default)]
pub(in crate::adapters::secondary::engine) struct TimelineState {
    /// Per element, per longhand: the value underneath and the value written.
    written: BTreeMap<NodeId, BTreeMap<String, Written>>,
}

impl TimelineState {
    /// Forgets the overrides of nodes that are leaving the tree.
    pub(in crate::adapters::secondary::engine) fn forget(
        &mut self,
        ids: &std::collections::BTreeSet<NodeId>,
    ) {
        self.written.retain(|node, _| !ids.contains(node));
    }

    /// True when no override is written.
    pub(in crate::adapters::secondary::engine) fn is_empty(&self) -> bool {
        self.written.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Written {
    /// The computed value before the animation wrote it, for implicit keyframes.
    underlying: String,
    /// What the animation wrote.
    value: String,
}

/// What a timeline follows the scroll of: an element, or the document.
#[derive(Debug, Clone, Copy)]
enum Port {
    Element(NodeId),
    Root,
}

/// A scroller along one axis: how far it is scrolled and can scroll, and its scrollport's
/// start (in viewport coordinates) and size.
#[derive(Debug, Clone, Copy, Default)]
struct Metrics {
    offset: f64,
    max: f64,
    start: f64,
    size: f64,
}

/// An animation an element runs on a scroll-driven timeline.
#[derive(Debug)]
struct Driven {
    node: NodeId,
    name: String,
    timeline: TimelineRef,
    timing: Timing,
    range: (RangeEdge, RangeEdge),
}

impl EngineDocument {
    /// A computed value, or empty when the element has none yet.
    fn computed(&self, node: NodeId, property: &str) -> String {
        self.computed_style(node, property).unwrap_or_default()
    }

    /// Runs the scroll-driven animations at the current scroll offsets and layout, writing or
    /// removing their overrides. True when an override changed, so the cascade and layout must
    /// run again.
    pub(super) fn run_scroll_timelines(&mut self) -> Result<bool, EngineError> {
        if !self.wants_scroll_driven() {
            return Ok(false);
        }
        let url = UrlExtraData(style::servo_arc::Arc::new(self.doc.url().clone()));
        let mut wanted = BTreeMap::new();
        for driven in self.scroll_driven_animations()? {
            let values = self.animated_values(&driven, &url).unwrap_or_default();
            wanted.insert(driven.node, values);
        }
        self.apply_overrides(wanted)
    }

    /// Every element whose animation runs on a scroll-driven timeline, in document order.
    fn scroll_driven_animations(&self) -> Result<Vec<Driven>, EngineError> {
        let mut out = Vec::new();
        for node in self.query_selector_all("*")? {
            let Ok(value) = self.computed_style(node, "animation-timeline") else {
                continue;
            };
            let Some(timeline) = parse::timeline(&value) else {
                continue;
            };
            let name = parse::first(&self.computed(node, "animation-name")).to_owned();
            if name.is_empty() || name == "none" {
                continue;
            }
            let iterations = parse::iterations(&self.computed(node, "animation-iteration-count"));
            // The range is one active interval: each iteration takes its share of it.
            let duration = if iterations.is_finite() && iterations > 0.0 {
                1.0 / iterations
            } else {
                1.0
            };
            let timing = Timing {
                duration,
                delay: 0.0,
                iterations,
                direction: parse::direction(&self.computed(node, "animation-direction")),
                fill: parse::fill(&self.computed(node, "animation-fill-mode")),
                easing: parse::easing(&self.computed(node, "animation-timing-function")),
            };
            let range = parse::range(&self.computed(node, "--sparklemotion-animation-range"));
            out.push(Driven {
                node,
                name,
                timeline,
                timing,
                range,
            });
        }
        Ok(out)
    }

    /// The values `driven` gives its element now, per longhand, or `None` when it has no effect
    /// (no keyframes, no timeline, or outside its range without a fill).
    fn animated_values(
        &self,
        driven: &Driven,
        url: &UrlExtraData,
    ) -> Option<BTreeMap<String, Written>> {
        let keyframes = self.css_keyframes(&driven.name)?;
        let (timeline, offset) = self.measure(driven)?;
        let at = timeline.progress(offset, driven.range.0, driven.range.1)?;
        let progress = driven.timing.progress(at)?.value;
        // Each longhand's keyframes, by offset; a later keyframe at the same offset wins.
        let mut stops: BTreeMap<String, Vec<(f64, String)>> = BTreeMap::new();
        for frame in &keyframes.frames {
            let offsets = frame
                .selectors
                .first()
                .map_or_default(|s| parse::keyframe_offsets(s));
            let mut text = String::new();
            for d in &frame.declarations {
                text.push_str(&d.name);
                text.push(':');
                text.push_str(&d.value);
                text.push(';');
            }
            for (name, value) in values::longhands(&text, url) {
                let list = stops.entry(name).or_default();
                for offset in &offsets {
                    list.retain(|(o, _)| o.total_cmp(offset).is_ne());
                    list.push((*offset, value.clone()));
                }
            }
        }
        let previous = self.shim.as_ref()?.timelines.written.get(&driven.node);
        let mut out = BTreeMap::new();
        for (name, mut list) in stops {
            let underlying = previous.and_then(|p| p.get(&name)).map_or_else(
                || self.computed(driven.node, &name),
                |w| w.underlying.clone(),
            );
            list.sort_by(|a, b| a.0.total_cmp(&b.0));
            // A missing `from` or `to` takes the value underneath.
            if list.first().is_none_or(|(o, _)| *o > 0.0) {
                list.insert(0, (0.0, underlying.clone()));
            }
            if list.last().is_none_or(|(o, _)| *o < 1.0) {
                list.push((1.0, underlying.clone()));
            }
            let offsets: Vec<f64> = list.iter().map(|(o, _)| *o).collect();
            let Some((from, to, t)) = keyframe_interval(&offsets, progress) else {
                continue;
            };
            let (Some((_, a)), Some((_, b))) = (list.get(from), list.get(to)) else {
                continue;
            };
            let value = values::mix(&underlying, a, b, t);
            let value = if self.declaration_is_valid(&name, &value) {
                value
            } else {
                values::discrete(a, b, t)
            };
            out.insert(name, Written { underlying, value });
        }
        Some(out)
    }

    /// Writes the overrides in `wanted` and removes the ones no animation wants any more.
    /// True when anything changed.
    fn apply_overrides(
        &mut self,
        wanted: BTreeMap<NodeId, BTreeMap<String, Written>>,
    ) -> Result<bool, EngineError> {
        let old = self
            .shim
            .as_mut()
            .map_or_default(|s| std::mem::take(&mut s.timelines.written));
        let mut changed = false;
        for (node, properties) in &old {
            for name in properties.keys() {
                let kept = wanted.get(node).is_some_and(|w| w.contains_key(name));
                if !kept {
                    self.remove_style_property(*node, name)?;
                    changed = true;
                }
            }
        }
        let mut written = BTreeMap::new();
        for (node, properties) in wanted {
            let mut kept = BTreeMap::new();
            for (name, value) in properties {
                let same = old
                    .get(&node)
                    .and_then(|p| p.get(&name))
                    .is_some_and(|w| w.value == value.value);
                if !same {
                    match self.set_style_property(node, &name, &value.value) {
                        Ok(()) => changed = true,
                        // A value the engine rejects leaves the property to the cascade.
                        Err(EngineError::InvalidDeclaration {
                            node: _,
                            property: _,
                            value: _,
                        }) => continue,
                        Err(error) => return Err(error),
                    }
                }
                kept.insert(name, value);
            }
            written.insert(node, kept);
        }
        if let Some(state) = self.shim.as_mut() {
            state.timelines.written = written;
        }
        Ok(changed)
    }

    /// The timeline `driven` follows, measured now, and the scroll offset along it.
    fn measure(&self, driven: &Driven) -> Option<(Timeline, f64)> {
        match &driven.timeline {
            TimelineRef::Scroll { scroller, axis } => {
                let port = match scroller {
                    Scroller::Root => Port::Root,
                    Scroller::Own => Port::Element(driven.node),
                    Scroller::Nearest => self.scroller_of(driven.node),
                };
                Some(self.scroll_timeline(port, *axis))
            }
            TimelineRef::View { axis, inset } => self.view_timeline(driven.node, *axis, *inset),
            TimelineRef::Named(name) => self.named_timeline(driven.node, name),
        }
    }

    fn scroll_timeline(&self, port: Port, axis: Axis) -> (Timeline, f64) {
        let m = self.metrics(port, axis);
        (Timeline::Scroll { max: m.max }, m.offset)
    }

    /// `subject`'s view progress timeline through its nearest scroller.
    fn view_timeline(&self, subject: NodeId, axis: Axis, inset: Inset) -> Option<(Timeline, f64)> {
        let m = self.metrics(self.scroller_of(subject), axis);
        let rect = self.rect_of(subject).ok()?;
        let (start, size) = match axis {
            Axis::Vertical => (rect.origin.y.0, rect.size.height.0),
            Axis::Horizontal => (rect.origin.x.0, rect.size.width.0),
        };
        let resolve = |o: RangeOffset| o.fraction.mul_add(m.size, o.px);
        let (inset_start, inset_end) = (resolve(inset.start), resolve(inset.end));
        let timeline = Timeline::View {
            subject_start: f64::from(start) - m.start + m.offset - inset_start,
            subject_size: f64::from(size),
            port_size: m.size - inset_start - inset_end,
        };
        Some((timeline, m.offset))
    }

    /// The timeline `name` that `node` sees: declared by it or an ancestor, or declared by a
    /// descendant of an ancestor whose `timeline-scope` hoists it.
    fn named_timeline(&self, node: NodeId, name: &str) -> Option<(Timeline, f64)> {
        let mut at = Some(node);
        while let Some(element) = at {
            if let Some(found) = self.declared_timeline(element, name) {
                return Some(found);
            }
            let scope = self.computed(element, "--sparklemotion-timeline-scope");
            if parse::names(&scope).contains(&name) {
                return self
                    .query_selector_all("*")
                    .ok()?
                    .into_iter()
                    .filter(|d| *d != element && self.is_ancestor(element, *d))
                    .find_map(|d| self.declared_timeline(d, name));
            }
            at = self.parent_element(element);
        }
        None
    }

    fn is_ancestor(&self, ancestor: NodeId, mut node: NodeId) -> bool {
        while let Some(parent) = self.parent_element(node) {
            if parent == ancestor {
                return true;
            }
            node = parent;
        }
        false
    }

    /// The timeline `element` declares as `name`, measured.
    fn declared_timeline(&self, element: NodeId, name: &str) -> Option<(Timeline, f64)> {
        if let Some(axis) = self.declares(element, "scroll-timeline", name) {
            return Some(self.scroll_timeline(Port::Element(element), axis));
        }
        let axis = self.declares(element, "view-timeline", name)?;
        let inset = parse::inset(&self.computed(element, "--sparklemotion-view-timeline-inset"));
        self.view_timeline(element, axis, inset)
    }

    /// The axis `element` declares `name` with in `<kind>-name` or the `<kind>` shorthand.
    fn declares(&self, element: NodeId, kind: &str, name: &str) -> Option<Axis> {
        let names = self.computed(element, &format!("--sparklemotion-{kind}-name"));
        if let Some(i) = parse::names(&names).iter().position(|n| *n == name) {
            let axis_list = self.computed(element, &format!("--sparklemotion-{kind}-axis"));
            let mut list = axis_list.split(',');
            let axis = list.clone().nth(i).or_else(|| list.next_back());
            return Some(axis.map_or(Axis::Vertical, parse::axis));
        }
        parse::shorthand(&self.computed(element, &format!("--sparklemotion-{kind}")))
            .into_iter()
            .find(|(n, _)| *n == name)
            .map(|(_, axis)| axis)
    }

    /// The nearest ancestor of `node` that is a scroll container, else the document.
    fn scroller_of(&self, node: NodeId) -> Port {
        let scrolls = |v: &str| matches!(v, "auto" | "scroll" | "hidden");
        let mut at = self.parent_element(node);
        while let Some(element) = at {
            if self.root() == Some(element) {
                break;
            }
            if scrolls(&self.computed(element, "overflow-y"))
                || scrolls(&self.computed(element, "overflow-x"))
            {
                return Port::Element(element);
            }
            at = self.parent_element(element);
        }
        Port::Root
    }

    /// A scroller's offset, range and scrollport along `axis`, as Blitz clamps its scrolling.
    fn metrics(&self, port: Port, axis: Axis) -> Metrics {
        let vertical = axis == Axis::Vertical;
        match port {
            Port::Root => {
                let viewport = self.media().viewport;
                let window = f64::from(if vertical {
                    viewport.height().0
                } else {
                    viewport.width().0
                });
                let content = self.doc.try_root_element().map_or(0.0, |root| {
                    let layout = root.final_layout();
                    f64::from(if vertical {
                        layout
                            .size
                            .height
                            .max(layout.scrollable_overflow_rect.bottom)
                    } else {
                        layout.size.width.max(layout.scrollable_overflow_rect.right)
                    })
                });
                let scroll = self.viewport_scroll();
                Metrics {
                    offset: f64::from(if vertical { scroll.y.0 } else { scroll.x.0 }),
                    max: (content - window).max(0.0),
                    start: 0.0,
                    size: window,
                }
            }
            Port::Element(element) => {
                let Some(node) = self.doc.get_node(blitz_id(element)) else {
                    return Metrics::default();
                };
                let layout = node.final_layout();
                let offset = node.scroll_offset();
                // Blitz moves a scroller's own box by its scroll offset; its scrollport stays.
                let own = if vertical { offset.y } else { offset.x };
                let top = self.rect_of(element).map_or(0.0, |r| {
                    f64::from(if vertical { r.origin.y.0 } else { r.origin.x.0 }) + own
                });
                if vertical {
                    Metrics {
                        offset: offset.y,
                        max: f64::from(layout.scroll_height()),
                        start: top + f64::from(layout.border.top),
                        size: f64::from(
                            layout.size.height
                                - layout.border.top
                                - layout.border.bottom
                                - layout.scrollbar_size.height,
                        ),
                    }
                } else {
                    Metrics {
                        offset: offset.x,
                        max: f64::from(layout.scroll_width()),
                        start: top + f64::from(layout.border.left),
                        size: f64::from(
                            layout.size.width
                                - layout.border.left
                                - layout.border.right
                                - layout.scrollbar_size.width,
                        ),
                    }
                }
            }
        }
    }
}
