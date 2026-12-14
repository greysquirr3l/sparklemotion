//! Form state the cascade cannot work out by itself, kept by a document with the CSS shim.
//!
//! Stylo's servo build never matches `:valid`, `:invalid`, `:required`, `:optional`,
//! `:placeholder-shown`, `:user-valid` or `:user-invalid`; the shim rewrites them to mirror
//! attributes, and [`resolve`](EngineDocument::resolve) brings those attributes up to date
//! before the cascade runs. `field-sizing: content` (which the shim moves to
//! `--ohmy-field-sizing`) needs computed styles and laid-out text, so it runs after the cascade
//! and, when a field's height changed, the cascade runs once more.
//!
//! `:user-valid` and `:user-invalid` only match once the user has interacted with a control
//! ([`mark_interacted`](EngineDocument::mark_interacted)): changed it and left it, toggled it,
//! chose from it, or tried to submit its form. A fresh form never shows errors.

use std::collections::{BTreeMap, BTreeSet};

use crate::adapters::secondary::css_shim;
use crate::domain::ids::NodeId;
use crate::domain::validity::Validity;

use super::document::EngineDocument;
use super::error::EngineError;

/// The controls form state is kept for.
const CONTROLS: &str = "input, textarea, select";

/// The controls the user has interacted with, and whether anything changed since the mirrors
/// were last brought up to date.
#[derive(Debug)]
pub(super) struct FormState {
    interacted: BTreeSet<NodeId>,
    /// The `height` last given to each `field-sizing: content` field, so an unchanged one is
    /// not written again (the declaration does not read back from the `style` attribute).
    sized: BTreeMap<NodeId, String>,
    stale: bool,
}

impl Default for FormState {
    fn default() -> Self {
        Self {
            interacted: BTreeSet::new(),
            sized: BTreeMap::new(),
            stale: true,
        }
    }
}

impl FormState {
    /// Something that can change a control's state happened; the next resolve syncs again.
    pub(super) const fn touch(&mut self) {
        self.stale = true;
    }

    pub(super) fn forget(&mut self, ids: &BTreeSet<NodeId>) {
        self.interacted.retain(|id| !ids.contains(id));
        self.sized.retain(|id, _| !ids.contains(id));
    }

    pub(super) fn is_empty(&self) -> bool {
        self.interacted.is_empty() && self.sized.is_empty()
    }
}

impl EngineDocument {
    /// Records that the user interacted with the control `node`, so `:user-valid` or
    /// `:user-invalid` applies to it from the next [`resolve`](Self::resolve). Returns `true`
    /// when this is new, and `false` when it was already recorded or the document reads CSS raw
    /// (where nothing matches those pseudo-classes).
    ///
    /// ```
    /// use ohmy::adapters::secondary::engine::{EngineDocument, EngineOptions};
    ///
    /// let mut doc = EngineDocument::from_html(
    ///     "<style>input:user-invalid{height:50px}</style><input id=a required>",
    ///     EngineOptions::default(),
    /// )?;
    /// let a = doc.element_by_id("a").ok_or("no input")?;
    /// doc.resolve(0.0)?;
    /// assert!(!doc.matches(a, "[data-ohmy-user-invalid]")?, "a fresh form shows no errors");
    /// assert!(doc.mark_interacted(a));
    /// doc.resolve(0.0)?;
    /// assert!(doc.matches(a, "[data-ohmy-user-invalid]")?);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn mark_interacted(&mut self, node: NodeId) -> bool {
        let Some(state) = self.shim.as_mut() else {
            return false;
        };
        state.forms.touch();
        state.forms.interacted.insert(node)
    }

    /// Marks the form state stale after a change to the document.
    pub(super) const fn touch_forms(&mut self) {
        if let Some(state) = self.shim.as_mut() {
            state.forms.touch();
        }
    }

    /// True when the mirrors are to be brought up to date before this resolve.
    pub(super) fn forms_stale(&self) -> bool {
        self.shim.as_ref().is_some_and(|s| s.forms.stale)
    }

    /// The mirrors are up to date as of the resolve that just finished.
    pub(super) const fn forms_synced(&mut self) {
        if let Some(state) = self.shim.as_mut() {
            state.forms.stale = false;
        }
    }

    /// Sets or clears the mirror attribute of `pseudo_class`, writing only on a change so an
    /// unchanged control is not restyled.
    fn set_form_mirror(
        &mut self,
        node: NodeId,
        pseudo_class: &str,
        on: bool,
    ) -> Result<(), EngineError> {
        let Some(name) = css_shim::mirror_attribute(pseudo_class) else {
            return Ok(());
        };
        if self.attribute(node, name)?.is_some() != on {
            self.mirror_state(node, pseudo_class, on)?;
        }
        Ok(())
    }

    /// Brings every control's mirror attributes up to date.
    pub(super) fn mirror_form_state(&mut self) -> Result<(), EngineError> {
        for node in self.query_selector_all(CONTROLS)? {
            let valid = self.validity(node).map(Validity::is_valid);
            self.set_form_mirror(node, ":valid", valid == Some(true))?;
            self.set_form_mirror(node, ":invalid", valid == Some(false))?;
            let required = self.attribute(node, "required")?.is_some();
            self.set_form_mirror(node, ":required", required)?;
            self.set_form_mirror(node, ":optional", !required)?;
            let placeholder = self.attribute(node, "placeholder")?.is_some()
                && self.control_value(node).is_some_and(|v| v.is_empty())
                && self
                    .text_field(node)
                    .is_none_or(|f| f.composition.is_none());
            self.set_form_mirror(node, ":placeholder-shown", placeholder)?;
            let judged = self
                .shim
                .as_ref()
                .is_some_and(|s| s.forms.interacted.contains(&node));
            self.set_form_mirror(node, ":user-valid", judged && valid == Some(true))?;
            self.set_form_mirror(node, ":user-invalid", judged && valid == Some(false))?;
        }
        Ok(())
    }

    /// `field-sizing: content`: each such field's height follows its text. The engine clamps
    /// the height it is given to the field's `min-height` and `max-height`, so those limits hold
    /// however they are written. Returns `true` when a height changed, so layout must run again.
    pub(super) fn size_fields_to_content(&mut self) -> Result<bool, EngineError> {
        let mut changed = false;
        for node in self.query_selector_all("input, textarea")? {
            let sizing = match self.computed_style(node, "--ohmy-field-sizing") {
                Ok(sizing) => sizing,
                // An element the cascade has not styled (`display: none` or similar) has no
                // box to size.
                Err(EngineError::NeedsResolve { operation: _ }) => continue,
                Err(error) => return Err(error),
            };
            if sizing.trim() != "content" {
                continue;
            }
            let Some(height) = self.field_content_height(node) else {
                continue;
            };
            let value = format!("{}px", height.ceil());
            let sized = self.shim.as_ref().and_then(|s| s.forms.sized.get(&node));
            if sized == Some(&value) {
                continue;
            }
            self.set_style_property(node, "height", &value)?;
            if let Some(state) = self.shim.as_mut() {
                state.forms.sized.insert(node, value);
            }
            changed = true;
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use crate::adapters::secondary::engine::{EngineDocument, EngineOptions};

    fn doc(html: &str) -> EngineDocument {
        let mut doc = EngineDocument::from_html(html, EngineOptions::default()).expect("parses");
        doc.resolve(0.0).expect("resolves");
        doc
    }

    #[test]
    fn validity_and_requirement_are_mirrored_on_resolve() {
        let doc = doc("<input id=a required><input id=b>");
        let a = doc.element_by_id("a").expect("exists");
        let b = doc.element_by_id("b").expect("exists");
        assert!(
            doc.matches(a, "[data-ohmy-invalid][data-ohmy-required]")
                .expect("matches")
        );
        assert!(
            doc.matches(b, "[data-ohmy-valid][data-ohmy-optional]")
                .expect("matches")
        );
    }

    #[test]
    fn placeholder_shown_follows_the_value() {
        let mut doc = doc("<input id=a placeholder=hint>");
        let a = doc.element_by_id("a").expect("exists");
        assert!(
            doc.matches(a, "[data-ohmy-placeholder-shown]")
                .expect("matches")
        );
        doc.set_attribute(a, "value", "x").expect("sets");
        doc.resolve(0.0).expect("resolves");
        assert!(
            !doc.matches(a, "[data-ohmy-placeholder-shown]")
                .expect("matches")
        );
    }

    #[test]
    fn user_validity_waits_for_interaction() {
        let mut doc = doc("<input id=a required>");
        let a = doc.element_by_id("a").expect("exists");
        assert!(!doc.matches(a, "[data-ohmy-user-invalid]").expect("matches"));
        assert!(doc.mark_interacted(a));
        assert!(!doc.mark_interacted(a), "already recorded");
        doc.resolve(0.0).expect("resolves");
        assert!(doc.matches(a, "[data-ohmy-user-invalid]").expect("matches"));
        assert!(!doc.matches(a, "[data-ohmy-user-valid]").expect("matches"));
    }

    #[test]
    fn a_raw_document_records_no_interaction() {
        let options = EngineOptions {
            raw_css: true,
            ..EngineOptions::default()
        };
        let mut doc = EngineDocument::from_html("<input id=a required>", options).expect("parses");
        let a = doc.element_by_id("a").expect("exists");
        assert!(!doc.mark_interacted(a));
        doc.resolve(0.0).expect("resolves");
        assert!(!doc.matches(a, "[data-ohmy-invalid]").expect("matches"));
    }

    #[test]
    fn field_sizing_content_sizes_on_the_first_resolve() {
        let doc = doc(
            "<style>textarea{field-sizing:content;box-sizing:border-box}</style>\
             <textarea id=t>one\ntwo\nthree\nfour\nfive</textarea>",
        );
        let t = doc.element_by_id("t").expect("exists");
        let height = doc.rect_of(t).expect("a box").size.height.0;
        assert!(
            height > 60.0,
            "five lines of text, not the default two rows: {height}"
        );
    }
}
