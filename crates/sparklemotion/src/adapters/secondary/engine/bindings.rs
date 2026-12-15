//! Opacity and transform transitions that Sparklemotion runs itself, so a frame can bind their values
//! (`domain::binding`) with no style or layout pass and no new display list.
//!
//! The engine would run them as transitions that need a resolve every frame, and after the
//! cascade that starts one its computed value is the start, not the target. So for an element
//! whose transitions name `opacity`, `transform`, `translate`, `scale` or `rotate`, Sparklemotion keeps
//! the author's transition lists and overrides them with those properties left out: the engine
//! goes straight to the new value, which the display list is built with, while Sparklemotion records a
//! [`Binding`] from the value shown before to that one, timed by the author's lists. Other
//! properties of the element still transition in the engine.
//!
//! Limits: an element's transition lists are read once, when Sparklemotion takes them over, so a later
//! change to them is not seen; `transition-property: all` stays with the engine; keyframe
//! animations of opacity and transforms still run in the engine.

use std::collections::{BTreeMap, BTreeSet};

use crate::domain::binding::{Binding, BoundValue};
use crate::domain::geometry::{Point, Px};
use crate::domain::ids::NodeId;
use crate::domain::transform::Affine2;

use super::discrete::{nth, seconds, split};
use super::document::EngineDocument;
use super::error::EngineError;

/// The properties that make up an element's transform.
const TRANSFORMS: [&str; 4] = ["transform", "translate", "scale", "rotate"];

/// The transition longhands, in the order the lists are kept.
const LISTS: [&str; 5] = [
    "transition-property",
    "transition-duration",
    "transition-delay",
    "transition-timing-function",
    "transition-behavior",
];

/// The transitions Sparklemotion runs, and the elements it took over.
#[derive(Debug, Default)]
pub(super) struct BindingState {
    /// The author's transition lists of each element Sparklemotion took over, in [`LISTS`] order.
    lists: BTreeMap<NodeId, [String; 5]>,
    /// What each of them showed before the cascade under way.
    before: Vec<Shown>,
    /// The transitions running.
    running: Vec<Binding>,
    /// Elements whose keyframe animation Sparklemotion took, with the `animation-name` it took.
    pub(super) keyframed: BTreeMap<NodeId, String>,
    /// Their animations, running or holding their last value.
    keyframes: Vec<Binding>,
}

impl BindingState {
    /// Forgets nodes that are leaving the tree.
    pub(super) fn forget(&mut self, ids: &BTreeSet<NodeId>) {
        self.lists.retain(|n, _| !ids.contains(n));
        self.before.retain(|s| !ids.contains(&s.node));
        self.running.retain(|b| !ids.contains(&b.node));
        self.keyframed.retain(|n, _| !ids.contains(n));
        self.keyframes.retain(|b| !ids.contains(&b.node));
    }

    /// Drops the keyframe animations of `node`.
    pub(super) fn drop_keyframes(&mut self, node: NodeId) {
        self.keyframes.retain(|b| b.node != node);
    }

    /// Adds keyframe animations.
    pub(super) fn add_keyframes(&mut self, bindings: Vec<Binding>) {
        self.keyframes.extend(bindings);
    }

    /// True when it keeps nothing per node.
    pub(super) fn is_empty(&self) -> bool {
        self.lists.is_empty()
            && self.before.is_empty()
            && self.running.is_empty()
            && self.keyframed.is_empty()
            && self.keyframes.is_empty()
    }
}

/// An element's opacity and transform as shown.
#[derive(Debug, Clone, Copy)]
struct Shown {
    node: NodeId,
    opacity: f32,
    transform: Affine2,
}

/// True when the two transforms differ by more than rounding.
fn moved(a: Affine2, b: Affine2) -> bool {
    [
        (a.a, b.a),
        (a.b, b.b),
        (a.c, b.c),
        (a.d, b.d),
        (a.e, b.e),
        (a.f, b.f),
    ]
    .iter()
    .any(|(x, y)| (x - y).abs() > 1e-5)
}

impl EngineDocument {
    /// The author's value of a transition longhand: the one Sparklemotion kept when it took the element
    /// over, else the computed one.
    pub(super) fn author_transition(&self, node: NodeId, property: &str) -> String {
        let kept = self.shim.as_ref().and_then(|s| {
            let lists = s.bindings.lists.get(&node)?;
            let index = LISTS.iter().position(|l| *l == property)?;
            lists.get(index).cloned()
        });
        kept.unwrap_or_else(|| self.computed_style(node, property).unwrap_or_default())
    }

    /// The opacity and transform `node` shows at `now`: a running transition's value, else its
    /// own.
    fn shown(&self, node: NodeId, now: f64) -> Shown {
        let mut shown = Shown {
            node,
            opacity: self
                .computed_style(node, "opacity")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(1.0),
            transform: self
                .transform_of(node)
                .ok()
                .flatten()
                .unwrap_or(Affine2::IDENTITY),
        };
        let running = self.shim.as_ref().map(|s| s.bindings.running.as_slice());
        for binding in running
            .unwrap_or_default()
            .iter()
            .filter(|b| b.node == node)
        {
            match binding.value_at(now) {
                Some(BoundValue::Opacity(v)) => shown.opacity = v,
                Some(BoundValue::Transform(m)) => shown.transform = m,
                Some(BoundValue::Parts(_)) | None => {}
            }
        }
        shown
    }

    /// Before a cascade that follows an edit: takes over the elements whose transitions name a
    /// bindable property, and reads what each shows.
    pub(super) fn note_bindings(&mut self, now: f64) -> Result<(), EngineError> {
        if !self.wants_bindings() {
            return Ok(());
        }
        let leaving = self.leaving_nodes();
        let mut before = Vec::new();
        for node in self.query_selector_all("*")? {
            if leaving.contains(&node) {
                continue;
            }
            let taken = self
                .shim
                .as_ref()
                .is_some_and(|s| s.bindings.lists.contains_key(&node));
            if !taken && !self.take_over(node)? {
                continue;
            }
            before.push(self.shown(node, now));
        }
        if let Some(state) = self.shim.as_mut() {
            state.bindings.before = before;
        }
        Ok(())
    }

    /// Takes `node`'s bindable transitions away from the engine when it has any. True when it
    /// did.
    fn take_over(&mut self, node: NodeId) -> Result<bool, EngineError> {
        if self.computed_style(node, "transition-property").is_err() {
            return Ok(false);
        }
        let mut lists: [String; 5] = Default::default();
        for (slot, property) in lists.iter_mut().zip(LISTS) {
            *slot = self.computed_style(node, property)?;
        }
        let [properties, durations, delays, easings, _] = &lists;
        let names = split(properties);
        let live = |i: usize| seconds(nth(durations, i)) > 0.0;
        let timing = |i: usize| (nth(durations, i), nth(delays, i), nth(easings, i));
        let mut taken: Vec<usize> = (0..names.len())
            .filter(|i| names.get(*i) == Some(&"opacity") && live(*i))
            .collect();
        // One binding carries the whole transform, so `transform`, `translate`, `scale` and
        // `rotate` are taken only when they share one timing.
        let shapes: Vec<usize> = (0..names.len())
            .filter(|i| names.get(*i).is_some_and(|n| TRANSFORMS.contains(n)) && live(*i))
            .collect();
        if let Some(first) = shapes.first()
            && shapes.iter().all(|i| timing(*i) == timing(*first))
        {
            taken.extend(&shapes);
        }
        if taken.is_empty() {
            return Ok(false);
        }
        // The same lists without the taken entries, so the engine keeps the others.
        let kept: Vec<usize> = (0..names.len()).filter(|i| !taken.contains(i)).collect();
        if kept.is_empty() {
            self.set_style_property(node, "transition-property", "none")?;
        } else {
            for (list, property) in lists.iter().zip(LISTS) {
                let filtered: Vec<&str> = kept.iter().map(|i| nth(list, *i)).collect();
                self.set_style_property(node, property, &filtered.join(", "))?;
            }
        }
        if let Some(state) = self.shim.as_mut() {
            state.bindings.lists.insert(node, lists);
        }
        Ok(true)
    }

    /// After the first cascade of an appearing element: what it shows is its starting style,
    /// which its transitions run from.
    pub(super) fn note_starting_values(&mut self, nodes: &[NodeId], now: f64) {
        let fresh: Vec<Shown> = nodes.iter().map(|n| self.shown(*n, now)).collect();
        if let Some(state) = self.shim.as_mut() {
            for shown in fresh {
                if let Some(slot) = state
                    .bindings
                    .before
                    .iter_mut()
                    .find(|s| s.node == shown.node)
                {
                    *slot = shown;
                }
            }
        }
    }

    /// After the cascade: starts a transition for each bindable value that changed.
    pub(super) fn bind_transitions(&mut self, now: f64) {
        let leaving = self.leaving_nodes();
        let before = self
            .shim
            .as_mut()
            .map_or_default(|s| std::mem::take(&mut s.bindings.before));
        let mut started = Vec::new();
        for old in before {
            if leaving.contains(&old.node) {
                continue;
            }
            let new = self.shown_now(old.node);
            let names = self.author_transition(old.node, "transition-property");
            let names = split(&names);
            // A property still in the engine's own lists is the engine's to transition.
            let engine = self
                .computed_style(old.node, "transition-property")
                .unwrap_or_default();
            let engine = split(&engine);
            let index = |wanted: &[&str]| {
                if engine.iter().any(|n| wanted.contains(n)) {
                    return None;
                }
                names.iter().position(|n| wanted.contains(n))
            };
            if (new.opacity - old.opacity).abs() > 1e-6
                && let Some(i) = index(&["opacity"])
            {
                started.push(Binding::transition(
                    old.node,
                    now,
                    self.transition_timing(old.node, i),
                    BoundValue::Opacity(old.opacity),
                    BoundValue::Opacity(new.opacity),
                    Point::default(),
                ));
            }
            if moved(new.transform, old.transform)
                && let Some(i) = index(&TRANSFORMS)
            {
                started.push(Binding::transition(
                    old.node,
                    now,
                    self.transition_timing(old.node, i),
                    BoundValue::Transform(old.transform),
                    BoundValue::Transform(new.transform),
                    self.transform_origin(old.node),
                ));
            }
        }
        if let Some(state) = self.shim.as_mut() {
            let running = &mut state.bindings.running;
            running.retain(|b| b.is_running(now));
            state
                .bindings
                .keyframes
                .retain(|b| b.is_running(now) || b.holds);
            for binding in started {
                let kind = is_opacity(&binding);
                running.retain(|b| b.node != binding.node || is_opacity(b) != kind);
                running.push(binding);
            }
        }
    }

    /// The element's own opacity and transform, ignoring running transitions.
    fn shown_now(&self, node: NodeId) -> Shown {
        Shown {
            node,
            opacity: self
                .computed_style(node, "opacity")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(1.0),
            transform: self
                .transform_of(node)
                .ok()
                .flatten()
                .unwrap_or(Affine2::IDENTITY),
        }
    }

    /// `transform-origin` in the border box, from its computed `x y` pixels.
    fn transform_origin(&self, node: NodeId) -> Point {
        let value = self
            .computed_style(node, "transform-origin")
            .unwrap_or_default();
        let mut px = value
            .split_whitespace()
            .map(|v| v.trim_end_matches("px").parse::<f32>().unwrap_or(0.0));
        Point::new(Px(px.next().unwrap_or(0.0)), Px(px.next().unwrap_or(0.0)))
    }

    fn leaving_nodes(&self) -> BTreeSet<NodeId> {
        self.shim
            .as_ref()
            .map_or_default(|s| s.discrete.leaving_nodes())
    }

    /// The transitions running, for the next display list.
    pub(super) fn running_bindings(&self) -> Vec<Binding> {
        self.shim.as_ref().map_or_default(|s| {
            // An animation outranks a transition of the same property, so it binds last.
            let mut all = s.bindings.running.clone();
            all.extend(s.bindings.keyframes.iter().cloned());
            all
        })
    }
}

/// True for a binding of opacity, false for one of a transform.
fn is_opacity(binding: &Binding) -> bool {
    matches!(binding.frames.first(), Some((_, BoundValue::Opacity(_))))
}

impl EngineDocument {
    /// Drops the transitions and animations that have ended, keeping animations that hold
    /// their last value. Every resolve does this, so a build never carries an ended one.
    pub(super) fn prune_bindings(&mut self, now: f64) {
        if let Some(state) = self.shim.as_mut() {
            state.bindings.running.retain(|b| b.is_running(now));
            state
                .bindings
                .keyframes
                .retain(|b| b.is_running(now) || b.holds);
        }
    }
}
