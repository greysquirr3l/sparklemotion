//! Keyboard focus inside a document: tab stops, moving focus, and activating the focused
//! element.

use gpui::Context;

use crate::domain::element_state::ElementState;
use crate::domain::focus::{Focusable, next_stop, tab_order};
use crate::domain::ids::NodeId;

use super::super::events::{DomEvent, DomEventKind, Handler, chain, link_around};
use super::DocumentModel;

/// Elements that take focus without a `tabindex`.
const NATURAL: &str = "a[href], area[href], button, input:not([type=hidden]), select, \
     textarea, summary, iframe, [contenteditable]";

/// Where focus is.
#[derive(Debug, Default)]
pub(in crate::adapters::primary::document) struct Focus {
    node: Option<NodeId>,
    /// Focus came from the keyboard, so `:focus-visible` matches.
    visible: bool,
}

impl DocumentModel {
    /// The elements that can take focus, in document order, with their `tabindex`.
    fn focusable(&self) -> Vec<Focusable> {
        let engine = &self.engine;
        let selector = format!("{NATURAL}, [tabindex]");
        let Ok(nodes) = engine.query_selector_all(&selector) else {
            return Vec::new();
        };
        nodes
            .into_iter()
            .filter(|n| !engine.matches(*n, ":disabled").unwrap_or(false))
            .filter(|n| {
                engine
                    .rect_of(*n)
                    .is_ok_and(|r| r.size.width.0 > 0.0 || r.size.height.0 > 0.0)
            })
            .map(|node| {
                let given = engine
                    .attribute(node, "tabindex")
                    .ok()
                    .flatten()
                    .and_then(|t| t.trim().parse::<i32>().ok());
                let natural = engine.matches(node, NATURAL).unwrap_or(false);
                Focusable {
                    node,
                    tab_index: given.unwrap_or(if natural { 0 } else { -1 }),
                }
            })
            .collect()
    }

    /// The element focused now.
    pub(in crate::adapters::primary::document) const fn focused(&self) -> Option<NodeId> {
        self.focus.node
    }

    /// Focuses `node` (or nothing), with `:focus-visible` when the keyboard moved focus.
    pub(in crate::adapters::primary::document) fn set_focus(
        &mut self,
        node: Option<NodeId>,
        visible: bool,
        cx: &mut Context<'_, Self>,
    ) {
        if self.focus.node == node && self.focus.visible == visible {
            return;
        }
        let old = self.focus.node;
        let was_visible = self.focus.visible;
        let result = self.edit(cx, |engine| {
            if let Some(old) = old {
                engine.set_state(old, ElementState::Focus, false)?;
                if was_visible {
                    engine.set_state(old, ElementState::FocusVisible, false)?;
                }
            }
            if let Some(new) = node {
                engine.set_state(new, ElementState::Focus, true)?;
                if visible {
                    engine.set_state(new, ElementState::FocusVisible, true)?;
                }
            }
            Ok::<(), crate::adapters::secondary::engine::EngineError>(())
        });
        Self::report(result, cx);
        self.focus = Focus {
            node,
            visible: visible && node.is_some(),
        };
        if old != node {
            self.field_focus_moved(old, node);
        }
    }

    /// Moves focus to the next (or previous) tab stop. Returns false when focus leaves the
    /// document past its last (or first) stop; the caller hands it to the window.
    pub(in crate::adapters::primary::document) fn move_focus(
        &mut self,
        backwards: bool,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let order = tab_order(&self.focusable());
        let next = next_stop(&order, self.focus.node, backwards);
        self.set_focus(next, true, cx);
        if let Some(node) = next {
            self.scroll_into_view(node, cx);
        }
        next.is_some()
    }

    /// Focuses what a click at `target` focuses: the nearest focusable element around it, or
    /// nothing.
    pub(in crate::adapters::primary::document) fn focus_from_click(
        &mut self,
        target: NodeId,
        cx: &mut Context<'_, Self>,
    ) {
        let focusable = self.focusable();
        let hit = chain(&self.engine, target)
            .into_iter()
            .find(|n| focusable.iter().any(|f| f.node == *n));
        self.set_focus(hit, false, cx);
    }

    /// The handlers Enter or Space on the focused element calls: its click, and the submit of
    /// its form when it is a submit button. Empty when nothing is focused.
    pub(in crate::adapters::primary::document) fn activate(
        &mut self,
        cx: &mut Context<'_, Self>,
    ) -> Vec<(Handler, DomEvent)> {
        let Some(target) = self.focus.node else {
            return Vec::new();
        };
        let mut out = self
            .handlers
            .deliveries(&self.engine, &DomEventKind::Click, target, None);
        if let Some(href) = link_around(&self.engine, target) {
            out.extend(self.handlers.deliveries(
                &self.engine,
                &DomEventKind::Navigate { href },
                target,
                None,
            ));
        }
        if let Some((button, form)) = self.submitted_form(target) {
            out.extend(self.submit(form, Some(button)));
        }
        out.extend(self.toggle_control(target, cx));
        self.open_menu(target, cx);
        if self.engine.is_text_field(target) {
            self.suggest(target, cx);
        }
        out
    }
}

impl DocumentModel {
    /// Activates `node` as Enter or Space would when it has focus: focuses it, then clicks it.
    #[cfg(test)]
    pub(in crate::adapters::primary::document) fn activate_node(
        &mut self,
        node: NodeId,
        cx: &mut Context<'_, Self>,
    ) -> Vec<(Handler, DomEvent)> {
        self.set_focus(Some(node), true, cx);
        self.activate(cx)
    }
}
