//! Form submission, and the interaction that makes `:user-valid` and `:user-invalid` apply.
//!
//! The engine keeps the form state itself (the mirror attributes the CSS shim rewrites
//! `:valid`, `:placeholder-shown`, `:user-invalid` and the rest to, and `field-sizing: content`
//! heights) and brings it up to date on every resolve; the view only reports interaction.

use crate::domain::ids::NodeId;

use super::super::events::{DomEvent, DomEventKind, Handler, chain};
use super::DocumentModel;

/// The controls a form validates.
const CONTROLS: &str = "input, textarea, select";

impl DocumentModel {
    /// The user interacted with `node`; `:user-valid` or `:user-invalid` applies to it from the
    /// next frame.
    pub(super) fn interacted(&mut self, node: NodeId) {
        if self.engine.mark_interacted(node) {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// The form a control or button belongs to.
    pub(super) fn form_of(&self, node: NodeId) -> Option<NodeId> {
        chain(&self.engine, node)
            .into_iter()
            .find(|n| self.engine.matches(*n, "form").unwrap_or(false))
    }

    /// The named values a form submits, in tree order: enabled controls with a `name` and a
    /// value (checked boxes only), and the button that submitted it.
    pub(in crate::adapters::primary::document) fn form_values(
        &self,
        form: NodeId,
        submitter: Option<NodeId>,
    ) -> Vec<(String, String)> {
        let engine = &self.engine;
        engine
            .query_selector_all("input, textarea, select, button")
            .unwrap_or_default()
            .into_iter()
            .filter(|n| self.form_of(*n) == Some(form))
            .filter(|n| !engine.matches(*n, ":disabled").unwrap_or(false))
            .filter(|n| {
                let button = engine
                    .matches(*n, "button, input[type=submit], input[type=image], input[type=reset], input[type=button]")
                    .unwrap_or(false);
                !button || Some(*n) == submitter
            })
            .filter_map(|n| {
                let name = engine.attribute(n, "name").ok().flatten()?;
                let value = engine.control_value(n).or_else(|| {
                    engine
                        .matches(n, "button")
                        .unwrap_or(false)
                        .then(|| engine.attribute(n, "value").ok().flatten().unwrap_or_default())
                })?;
                (!name.is_empty()).then_some((name, value))
            })
            .collect()
    }

    /// Submits `form`: every control in it now shows `:user-valid` or `:user-invalid`, and the
    /// submit handlers run with its values unless a control is invalid, which blocks it.
    pub(super) fn submit(
        &mut self,
        form: NodeId,
        submitter: Option<NodeId>,
    ) -> Vec<(Handler, DomEvent)> {
        let controls: Vec<NodeId> = self
            .engine
            .query_selector_all(CONTROLS)
            .unwrap_or_default()
            .into_iter()
            .filter(|n| self.form_of(*n) == Some(form))
            .collect();
        let mut valid = true;
        for control in &controls {
            self.interacted(*control);
            valid &= self
                .engine
                .validity(*control)
                .is_none_or(crate::domain::validity::Validity::is_valid);
        }
        if !valid {
            return Vec::new();
        }
        let values = self.form_values(form, submitter);
        self.handlers
            .deliveries(&self.engine, &DomEventKind::Submit { values }, form, None)
    }
}
