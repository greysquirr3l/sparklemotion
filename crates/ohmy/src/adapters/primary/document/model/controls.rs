//! Operating check boxes, radio buttons and range sliders.

use gpui::Context;

use crate::domain::element_state::ElementState;
use crate::domain::geometry::Point;
use crate::domain::ids::NodeId;

use super::super::events::{DomEvent, DomEventKind, Handler};
use super::DocumentModel;

/// What kind of control an element is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    Checkbox,
    Radio,
    Range,
}

impl DocumentModel {
    fn control(&self, node: NodeId) -> Option<Control> {
        if self.engine.matches(node, ":disabled").unwrap_or(true) {
            return None;
        }
        let kind = self.engine.attribute(node, "type").ok().flatten()?;
        if !self.engine.matches(node, "input").unwrap_or(false) {
            return None;
        }
        match kind.trim().to_ascii_lowercase().as_str() {
            "checkbox" => Some(Control::Checkbox),
            "radio" => Some(Control::Radio),
            "range" => Some(Control::Range),
            _ => None,
        }
    }

    /// The `input` and `change` handlers of a control whose value changed.
    fn changed_control(&mut self, node: NodeId) -> Vec<(Handler, DomEvent)> {
        self.interacted(node);
        let mut out = self
            .handlers
            .deliveries(&self.engine, &DomEventKind::Input, node, None);
        out.extend(
            self.handlers
                .deliveries(&self.engine, &DomEventKind::Change, node, None),
        );
        out
    }

    /// The radio buttons in `node`'s group: same `name`, same form (or both in none).
    fn radio_group(&self, node: NodeId) -> Vec<NodeId> {
        let Some(name) = self.engine.attribute(node, "name").ok().flatten() else {
            return vec![node];
        };
        let form = |n: NodeId| {
            super::super::events::chain(&self.engine, n)
                .into_iter()
                .find(|a| self.engine.matches(*a, "form").unwrap_or(false))
        };
        let own = form(node);
        self.engine
            .query_selector_all("input[type=radio]")
            .unwrap_or_default()
            .into_iter()
            .filter(|n| {
                self.engine.attribute(*n, "name").ok().flatten().as_deref() == Some(name.as_str())
                    && form(*n) == own
            })
            .collect()
    }

    /// A click (or Space) on `node`: toggles a check box, checks a radio button and unchecks
    /// the rest of its group. Returns the events to fire; nothing for anything else.
    pub(super) fn toggle_control(
        &mut self,
        node: NodeId,
        cx: &mut Context<'_, Self>,
    ) -> Vec<(Handler, DomEvent)> {
        let checked = |model: &Self, n| {
            model
                .engine
                .has_state(n, ElementState::Checked)
                .unwrap_or(false)
        };
        match self.control(node) {
            Some(Control::Checkbox) => {
                let on = !checked(self, node);
                let result = self.edit(cx, |engine| {
                    engine.set_state(node, ElementState::Checked, on)
                });
                Self::report(result, cx);
                self.changed_control(node)
            }
            Some(Control::Radio) if !checked(self, node) => {
                let group = self.radio_group(node);
                let result = self.edit(cx, |engine| {
                    for other in group.iter().filter(|n| **n != node) {
                        engine.set_state(*other, ElementState::Checked, false)?;
                    }
                    engine.set_state(node, ElementState::Checked, true)
                });
                Self::report(result, cx);
                self.changed_control(node)
            }
            _ => Vec::new(),
        }
    }

    /// A press or drag at `point` on a range slider sets its value. Returns false when `node`
    /// is not one.
    pub(super) fn slide(&mut self, node: NodeId, point: Point, cx: &mut Context<'_, Self>) -> bool {
        if self.control(node) != Some(Control::Range) {
            return false;
        }
        let Ok(rect) = self.engine.rect_of(node) else {
            return false;
        };
        let number = |name: &str, default: f64| {
            self.engine
                .attribute(node, name)
                .ok()
                .flatten()
                .and_then(|v| v.trim().parse::<f64>().ok())
                .filter(|v| v.is_finite())
                .unwrap_or(default)
        };
        let (min, max) = (number("min", 0.0), number("max", 100.0));
        let step = number("step", 1.0).max(f64::MIN_POSITIVE);
        let width = f64::from(rect.size.width.0).max(1.0);
        let fraction = (f64::from(point.x.0 - rect.origin.x.0) / width).clamp(0.0, 1.0);
        let raw = (max - min).max(0.0).mul_add(fraction, min);
        let value = ((raw - min) / step)
            .round()
            .mul_add(step, min)
            .clamp(min, max.max(min));
        let text = format!("{value}");
        if self
            .engine
            .attribute(node, "value")
            .ok()
            .flatten()
            .as_deref()
            == Some(text.as_str())
        {
            return true;
        }
        let result = self.edit(cx, |engine| engine.set_attribute(node, "value", &text));
        Self::report(result, cx);
        let events = self.changed_control(node);
        self.queue(events);
        true
    }
}
