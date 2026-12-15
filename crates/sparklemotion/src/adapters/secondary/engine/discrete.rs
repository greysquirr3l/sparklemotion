//! Exit transitions with `transition-behavior: allow-discrete`: an element whose `display`
//! turns to `none` stays displayed until its `display` transition ends, and its other
//! transitions run meanwhile, so a popover can fade out before it goes.
//!
//! The engine flips `display` at once and, with the element gone, drops its transitions. So
//! before each cascade that follows an edit, Sparklemotion reads the display and the transitioned values
//! of every element whose transitions allow discrete `display`. After the cascade, each of them
//! that became `display: none` keeps its old display as an inline override, and Sparklemotion runs its
//! other transitions from the values read before (`domain::animation` on the injected clock,
//! written as `calc()` or `color-mix()` overrides). Its own transitions are switched off while
//! it leaves, so the engine does not transition between Sparklemotion's values. When the `display`
//! transition ends, the overrides go and the element is `display: none`.
//!
//! Limits: `transition-property: all` covers the properties in [`ALL`]; an element shown again
//! while it leaves finishes leaving first.

use std::collections::{BTreeMap, BTreeSet};

use crate::domain::animation::{Direction, Fill, Timing};
use crate::domain::ids::NodeId;

use super::document::EngineDocument;
use super::error::EngineError;
use super::timelines::{parse, values};

/// The properties `transition-property: all` is taken to cover for an element leaving.
const ALL: &[&str] = &[
    "opacity",
    "transform",
    "translate",
    "scale",
    "rotate",
    "filter",
    "color",
    "background-color",
    "width",
    "height",
    "top",
    "right",
    "bottom",
    "left",
];

/// Elements that may leave, and the ones leaving.
#[derive(Debug, Default)]
pub(super) struct DiscreteState {
    /// Read before the cascade under way.
    before: Vec<Before>,
    /// Elements held displayed while they leave.
    leaving: BTreeMap<NodeId, Exit>,
}

impl DiscreteState {
    /// Forgets nodes that are leaving the tree.
    pub(super) fn forget(&mut self, ids: &BTreeSet<NodeId>) {
        self.before.retain(|b| !ids.contains(&b.node));
        self.leaving.retain(|n, _| !ids.contains(n));
    }

    /// True when it keeps nothing per node.
    pub(super) fn is_empty(&self) -> bool {
        self.before.is_empty() && self.leaving.is_empty()
    }

    /// The elements leaving.
    pub(super) fn leaving_nodes(&self) -> BTreeSet<NodeId> {
        self.leaving.keys().copied().collect()
    }

    /// True while an element is leaving, so frames must keep coming.
    pub(super) fn is_running(&self) -> bool {
        !self.leaving.is_empty()
    }
}

/// An element whose transitions allow discrete `display`, as it was before the cascade.
#[derive(Debug)]
struct Before {
    node: NodeId,
    display: String,
    /// How long `display` holds: the delay plus the duration of its transition.
    hold: f64,
    /// Each other transitioned property: its value, and its transition's timing.
    values: Vec<(String, String, Timing)>,
}

/// An element leaving.
#[derive(Debug)]
struct Exit {
    start: f64,
    end: f64,
    tracks: Vec<Track>,
}

/// One property transitioning while its element leaves.
#[derive(Debug)]
struct Track {
    property: String,
    from: String,
    to: String,
    timing: Timing,
    written: String,
}

/// The `index`th item of a computed list, which repeats when shorter than the property list.
pub(super) fn nth(list: &str, index: usize) -> &str {
    let items = split(list);
    let len = items.len().max(1);
    items.get(index % len).copied().unwrap_or("")
}

/// The items of a comma-separated list, ignoring commas inside parentheses.
pub(super) fn split(list: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0_usize;
    let mut start = 0;
    for (i, c) in list.char_indices() {
        match c {
            '(' => depth = depth.saturating_add(1),
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push(list.get(start..i).unwrap_or("").trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(list.get(start..).unwrap_or("").trim());
    out
}

/// A computed time (`0.3s`, `300ms`) in seconds.
pub(super) fn seconds(time: &str) -> f64 {
    let time = time.trim();
    let value = time.strip_suffix("ms").map_or_else(
        || time.trim_end_matches('s').parse::<f64>(),
        |ms| ms.parse::<f64>().map(|v| v / 1000.0),
    );
    value.ok().filter(|v| v.is_finite()).unwrap_or(0.0)
}

impl EngineDocument {
    /// The timing of the `index`th transition of `node`.
    pub(super) fn transition_timing(&self, node: NodeId, index: usize) -> Timing {
        let at = |property: &str| self.author_transition(node, property);
        Timing {
            duration: seconds(nth(&at("transition-duration"), index)).max(0.0),
            delay: seconds(nth(&at("transition-delay"), index)),
            iterations: 1.0,
            direction: Direction::Normal,
            // Before its delay a transition shows where it starts, after its end where it ends.
            fill: Fill::Both,
            easing: parse::easing(nth(&at("transition-timing-function"), index)),
        }
    }

    /// Before a cascade that follows an edit: reads the elements whose transitions allow
    /// discrete `display`, as they are now.
    pub(super) fn note_discrete(&mut self) -> Result<(), EngineError> {
        if !self.wants_discrete() {
            return Ok(());
        }
        let leaving: BTreeSet<NodeId> = self
            .shim
            .as_ref()
            .map_or_default(|s| s.discrete.leaving.keys().copied().collect());
        let mut found = Vec::new();
        for node in self.query_selector_all("*")? {
            if leaving.contains(&node) {
                continue;
            }
            let behavior = self.author_transition(node, "transition-behavior");
            if !behavior.contains("allow-discrete") {
                continue;
            }
            let display = self.computed_style(node, "display").unwrap_or_default();
            if display.is_empty() || display == "none" {
                continue;
            }
            let properties = self.author_transition(node, "transition-property");
            let names = split(&properties);
            let display_at = names
                .iter()
                .position(|p| *p == "display")
                .or_else(|| names.iter().position(|p| *p == "all"));
            let Some(display_at) = display_at else {
                continue;
            };
            if nth(&behavior, display_at) != "allow-discrete" {
                continue;
            }
            let display_timing = self.transition_timing(node, display_at);
            let hold = display_timing.delay + display_timing.duration;
            if hold <= 0.0 {
                continue;
            }
            let mut values = Vec::new();
            for (index, name) in names.iter().enumerate() {
                let covered: Vec<&str> = if *name == "all" {
                    ALL.to_vec()
                } else {
                    vec![*name]
                };
                for property in covered {
                    if matches!(property, "display" | "overlay" | "none") {
                        continue;
                    }
                    let Ok(value) = self.computed_style(node, property) else {
                        continue;
                    };
                    values.retain(|(p, _, _): &(String, String, Timing)| p != property);
                    values.push((
                        property.to_owned(),
                        value,
                        self.transition_timing(node, index),
                    ));
                }
            }
            found.push(Before {
                node,
                display,
                hold,
                values,
            });
        }
        if let Some(state) = self.shim.as_mut() {
            state.discrete.before = found;
        }
        Ok(())
    }

    /// After the cascade: holds the elements read before it that became `display: none`.
    /// True when it held any, so the cascade runs again.
    pub(super) fn hold_discrete(&mut self, now: f64) -> Result<bool, EngineError> {
        let before = self
            .shim
            .as_mut()
            .map_or_default(|s| std::mem::take(&mut s.discrete.before));
        let mut held = false;
        for b in before {
            if self.computed_style(b.node, "display").unwrap_or_default() != "none" {
                continue;
            }
            let mut tracks = Vec::new();
            for (property, from, timing) in b.values {
                let to = self.computed_style(b.node, &property).unwrap_or_default();
                if to != from && !to.is_empty() {
                    tracks.push(Track {
                        property,
                        written: from.clone(),
                        from,
                        to,
                        timing,
                    });
                }
            }
            self.set_style_property(b.node, "transition", "none")?;
            self.set_style_property(b.node, "display", &b.display)?;
            for track in &tracks {
                self.write_track(b.node, track)?;
            }
            if let Some(state) = self.shim.as_mut() {
                state.discrete.leaving.insert(
                    b.node,
                    Exit {
                        start: now,
                        end: now + b.hold,
                        tracks,
                    },
                );
            }
            held = true;
        }
        Ok(held)
    }

    /// Before a cascade: moves the leaving elements on to `now`, and lets the ones whose
    /// `display` transition has ended go.
    pub(super) fn advance_discrete(&mut self, now: f64) -> Result<(), EngineError> {
        let leaving = self
            .shim
            .as_mut()
            .map_or_default(|s| std::mem::take(&mut s.discrete.leaving));
        let mut still = BTreeMap::new();
        for (node, mut exit) in leaving {
            if now >= exit.end {
                for track in &exit.tracks {
                    self.remove_style_property(node, &track.property)?;
                }
                self.remove_style_property(node, "display")?;
                self.remove_style_property(node, "transition")?;
                continue;
            }
            for track in &mut exit.tracks {
                let t = track
                    .timing
                    .progress(now - exit.start)
                    .map_or(1.0, |p| p.value);
                let value = values::mix(&track.from, &track.from, &track.to, t);
                if value != track.written {
                    track.written = value;
                    self.write_track(node, track)?;
                }
            }
            still.insert(node, exit);
        }
        if let Some(state) = self.shim.as_mut() {
            state.discrete.leaving = still;
        }
        Ok(())
    }

    fn write_track(&mut self, node: NodeId, track: &Track) -> Result<(), EngineError> {
        match self.set_style_property(node, &track.property, &track.written) {
            // A value the engine cannot interpolate jumps to the end.
            Err(EngineError::InvalidDeclaration {
                node: _,
                property: _,
                value: _,
            }) => self.set_style_property(node, &track.property, &track.to),
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_split_and_repeat() {
        assert_eq!(split("opacity, display"), ["opacity", "display"]);
        assert_eq!(nth("1s", 3), "1s");
        assert_eq!(
            nth("ease, cubic-bezier(0, 0, 1, 1)", 1),
            "cubic-bezier(0, 0, 1, 1)"
        );
        assert_eq!(seconds("300ms"), 0.3);
        assert_eq!(seconds("1.5s"), 1.5);
    }
}
