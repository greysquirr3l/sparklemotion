//! Form state the cascade cannot work out by itself, kept by a document with the CSS shim.
//!
//! Stylo's servo build never matches `:valid`, `:invalid`, `:required`, `:optional`,
//! `:placeholder-shown`, `:user-valid` or `:user-invalid`; the shim rewrites them to mirror
//! attributes, and [`resolve`](EngineDocument::resolve) brings those attributes up to date
//! before the cascade runs. `field-sizing: content` (which the shim moves to
//! `--sparklemotion-field-sizing`) needs computed styles and laid-out text, so it runs after the cascade
//! and, when a field's height changed, the cascade runs once more.
//!
//! `:user-valid` and `:user-invalid` only match once the user has interacted with a control
//! ([`mark_interacted`](EngineDocument::mark_interacted)): changed it and left it, toggled it,
//! chose from it, or tried to submit its form. A fresh form never shows errors.

use std::collections::{BTreeMap, BTreeSet};

use crate::adapters::secondary::css_shim;
use crate::domain::ids::NodeId;
use crate::domain::validity::Validity;

use style::values::generics::length::GenericSize;

use super::document::EngineDocument;
use super::error::EngineError;
use super::query::blitz_id;

/// The controls form state is kept for.
const CONTROLS: &str = "input, textarea, select";

/// The controls whose line height the engine works out.
const TEXT_CONTROLS: &str = "input, textarea";

/// The property the engine writes a text control's line height into.
const LINE_HEIGHT: &str = "line-height";

/// The property the engine writes a text control's baseline offset into.
const VERTICAL_ALIGN: &str = "vertical-align";

/// The property the engine writes a text control's default width into.
const WIDTH: &str = "width";

/// The controls the user has interacted with, and whether anything changed since the mirrors
/// were last brought up to date.
#[derive(Debug)]
pub(super) struct FormState {
    interacted: BTreeSet<NodeId>,
    /// The `height` and `width` last given to each `field-sizing: content` field, so an
    /// unchanged one is not written again (the declaration does not read back from the `style`
    /// attribute).
    sized: BTreeMap<NodeId, (String, String)>,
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
    /// use sparklemotion::adapters::secondary::engine::{EngineDocument, EngineOptions};
    ///
    /// let mut doc = EngineDocument::from_html(
    ///     "<style>input:user-invalid{height:50px}</style><input id=a required>",
    ///     EngineOptions::default(),
    /// )?;
    /// let a = doc.element_by_id("a").ok_or("no input")?;
    /// doc.resolve(0.0)?;
    /// assert!(!doc.matches(a, "[data-sparklemotion-user-invalid]")?, "a fresh form shows no errors");
    /// assert!(doc.mark_interacted(a));
    /// doc.resolve(0.0)?;
    /// assert!(doc.matches(a, "[data-sparklemotion-user-invalid]")?);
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

    /// The line height the cascade computed, as it computed it: the engine's own value when
    /// it has written one, and the CSS's otherwise.
    ///
    /// An element the cascade has not styled has no line height to read: Stylo resolves one
    /// against the font, which it can only do with a layout.
    fn raw_line_height(&self, node: NodeId) -> Result<String, EngineError> {
        if self.node(node)?.primary_styles().is_none() {
            return Err(EngineError::NeedsResolve {
                operation: "line_height",
            });
        }
        self.guard("line_height", |doc| {
            doc.resolved_style_value(blitz_id(node), "line-height")
        })
    }

    /// Gives every text control the line height its font reports, so that its content box is
    /// the font's line box and the `lh` unit resolves against it.
    ///
    /// Stylo's servo build has no font metrics: `line-height: normal` computes to nothing, so
    /// Blitz sizes a text control's content box at 1.2em and the `lh` unit is zero. The engine
    /// gives the control the height its own font reports instead, which is what Chrome lays the
    /// text out in.
    ///
    /// A control whose CSS sets a line height keeps it: the engine's own value only stands in
    /// for `normal`. Returns `true` when a line height changed, so layout must run again.
    pub(super) fn size_text_controls(&mut self) -> Result<bool, EngineError> {
        let mut changed = false;
        for node in self.query_selector_all(TEXT_CONTROLS)? {
            let computed = match self.raw_line_height(node) {
                Ok(computed) => computed,
                // An element the cascade has not styled (`display: none` or similar) has no
                // box to size.
                Err(EngineError::NeedsResolve { operation: _ }) => continue,
                Err(error) => return Err(error),
            };
            let written = self.line_heights.borrow().get(&node).cloned();
            // The computed line height is the engine's own value once it has written one, so
            // what the engine last wrote is what tells the two apart.
            if computed.trim() != "normal" && written.as_deref() != Some(computed.trim()) {
                continue;
            }
            let Some(height) = self.field_line_height(node) else {
                continue;
            };
            let value = format!("{height}px");
            if written.as_deref() == Some(value.as_str()) {
                continue;
            }
            self.set_style_property(node, LINE_HEIGHT, &value)?;
            self.line_heights.borrow_mut().insert(node, value);
            changed = true;
        }
        Ok(changed)
    }

    /// A text control's box crosses the line's baseline in Chrome: its text sits on the
    /// baseline, and the box reaches below it by the space its padding and the font's
    /// descent take. The engine's control has no baseline of its own: it sits on the line's
    /// baseline, and the line's descent hangs below it, so the box around the control is a
    /// descent taller than Chrome's and the text beside it rides lower.
    ///
    /// A vertical alignment of that distance below the baseline puts the control's box where
    /// Chrome puts it: the box then reaches below the baseline as it does in Chrome, the
    /// line's baseline is where Chrome's is, and the line box reaches below the baseline as
    /// far as Chrome's does, so the next line of the page starts where it starts in Chrome.
    ///
    /// The alignment is the engine's own, so it goes into the element's style and is
    /// tracked: the computed style reports the author's alignment, and an alignment that has
    /// not changed is not written again.
    pub(super) fn place_text_controls(&mut self) -> Result<bool, EngineError> {
        let mut changed = false;
        for node in self.query_selector_all(TEXT_CONTROLS)? {
            if !self.is_text_field(node) {
                continue;
            }
            // Only a control in a line box has a baseline to sit on.
            let display = match self.computed_style(node, "display") {
                Ok(display) => display,
                // An element the cascade has not styled (`display: none` or similar) has no
                // box to place.
                Err(EngineError::NeedsResolve { operation: _ }) => continue,
                Err(error) => return Err(error),
            };
            if !matches!(display.trim(), "inline" | "inline-block") {
                continue;
            }
            // Chrome gives a textarea a baseline at its bottom margin edge, as it does a
            // replaced element: only a single-line control has a baseline at its text.
            if self.text_field(node).is_some_and(|field| field.multiline) {
                continue;
            }
            let Some(offset) = self.field_baseline_offset(node) else {
                continue;
            };
            if offset <= 0.0 {
                continue;
            }
            // Only a control that stands on the line's baseline is moved: another alignment
            // places the box by its own rules, and the engine leaves the author's alone.
            let align = match self.computed_style(node, VERTICAL_ALIGN) {
                Ok(align) => align,
                Err(EngineError::NeedsResolve { operation: _ }) => continue,
                Err(error) => return Err(error),
            };
            if align.trim() != "baseline" {
                continue;
            }
            let value = format!("-{offset}px");
            let written = self
                .baseline_aligns
                .borrow()
                .get(&node)
                .is_some_and(|written| written == &value);
            if written {
                continue;
            }
            self.set_style_property(node, VERTICAL_ALIGN, &value)?;
            self.baseline_aligns.borrow_mut().insert(node, value);
            changed = true;
        }
        Ok(changed)
    }

    /// Gives every text control that has no width of its own the width Chrome gives it: the
    /// number of characters it holds, each as wide as a character of its font.
    ///
    /// Chrome sizes a control with no width in its style from the `size` attribute of an
    /// input, or the `cols` attribute of a textarea. The engine's control had a fixed width
    /// instead, so a page laid out around it was laid out around the wrong width, and
    /// everything after it on the line sat in the wrong place.
    ///
    /// A control whose CSS gives it a width keeps it, and a `field-sizing: content` control
    /// follows its text. The width is the engine's own, so it goes into the element's style
    /// and is tracked: a width that has not changed is not written again.
    ///
    /// Returns `true` when a width changed, so layout must run again.
    pub(super) fn size_text_control_widths(&mut self) -> Result<bool, EngineError> {
        let mut changed = false;
        for node in self.query_selector_all(TEXT_CONTROLS)? {
            if !self.is_text_field(node) {
                continue;
            }
            // A control that sizes itself to its text has a width of its own.
            let sizing = match self.computed_style(node, "--sparklemotion-field-sizing") {
                Ok(sizing) => sizing,
                // An element the cascade has not styled (`display: none` or similar) has no
                // box to size.
                Err(EngineError::NeedsResolve { operation: _ }) => continue,
                Err(error) => return Err(error),
            };
            if sizing.trim() == "content" {
                continue;
            }
            // A control with a width of its own keeps it, and so does an element the
            // cascade has not styled, which has no width to read.
            match self.width_is_engines_own(node) {
                Some(true) => {}
                Some(false) | None => continue,
            }
            let Some(content) = self.field_default_width(node) else {
                continue;
            };
            // Chrome's width is the width of the content box. A control that takes its
            // border and its padding into its width is given the width of its border box
            // instead, so that its box is as wide as Chrome's.
            let frame = self.field_frame_width(node).unwrap_or(0.0);
            let border_box = self
                .doc
                .resolved_style_value(blitz_id(node), "box-sizing")
                .trim()
                == "border-box";
            let width = if border_box { content + frame } else { content };
            if self
                .widths
                .borrow()
                .get(&node)
                .is_some_and(|written| (*written - width).abs() < 0.01)
            {
                continue;
            }
            self.set_style_property(node, WIDTH, &format!("{width}px"))?;
            self.widths.borrow_mut().insert(node, width);
            changed = true;
        }
        Ok(changed)
    }

    /// The width of a text control's frame: the padding and the border beside its content.
    fn field_frame_width(&self, node: NodeId) -> Option<f32> {
        let mut frame = 0.0;
        for property in [
            "padding-left",
            "padding-right",
            "border-left-width",
            "border-right-width",
        ] {
            let value = self.computed_style(node, property).ok()?;
            frame += super::computed::length::px(value.trim())?;
        }
        Some(frame)
    }

    /// Whether the width of a text control is the engine's own, or the author gave the
    /// control none: a control with a width of its own keeps it.
    ///
    /// The cascade's own width tells whether the author gave one. The used width cannot:
    /// Blitz gives a text control a width of its own (300 pixels) when the author gave none,
    /// and the engine's own width goes into the element's style, where the author cannot
    /// change it.
    fn width_is_engines_own(&self, node: NodeId) -> Option<bool> {
        let n = self.doc.get_node(blitz_id(node))?;
        let styles = n.primary_styles()?;
        if matches!(styles.get_position().width, GenericSize::Auto) {
            return Some(true);
        }
        // The engine may have written a width itself: the cascade's width is then its own.
        let written = self.widths.borrow().get(&node).copied()?;
        let used = self.computed_style(node, WIDTH).ok()?;
        let used = super::computed::length::px(used.trim())?;
        Some((used - written).abs() < 0.01)
    }

    /// `field-sizing: content`: each such field's height and width follow its text. The engine
    /// clamps the height it is given to the field's `min-height` and `max-height`, so those
    /// limits hold however they are written. Returns `true` when a size changed, so layout must
    /// run again.
    pub(super) fn size_fields_to_content(&mut self) -> Result<bool, EngineError> {
        let mut changed = false;
        for node in self.query_selector_all("input, textarea")? {
            let sizing = match self.computed_style(node, "--sparklemotion-field-sizing") {
                Ok(sizing) => sizing,
                // An element the cascade has not styled (`display: none` or similar) has no
                // box to size.
                Err(EngineError::NeedsResolve { operation: _ }) => continue,
                Err(error) => return Err(error),
            };
            if sizing.trim() != "content" {
                continue;
            }
            let previous = self
                .shim
                .as_ref()
                .and_then(|s| s.forms.sized.get(&node))
                .cloned()
                .unwrap_or_default();
            let mut sizes = previous;
            let Some(height) = self.field_content_height(node) else {
                continue;
            };
            let value = format!("{}px", height.ceil());
            if sizes.0 != value {
                self.set_style_property(node, "height", &value)?;
                sizes.0 = value;
                changed = true;
            }
            // The width follows the text as well: Chrome sizes a `field-sizing: content` field
            // to the widest line it holds.
            if let Some(width) = self.field_content_width(node)
                && width > 0.0
            {
                let value = format!("{width}px");
                if sizes.1 != value {
                    self.set_style_property(node, "width", &value)?;
                    sizes.1 = value;
                    changed = true;
                }
            }
            if let Some(state) = self.shim.as_mut() {
                state.forms.sized.insert(node, sizes);
            }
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
            doc.matches(
                a,
                "[data-sparklemotion-invalid][data-sparklemotion-required]"
            )
            .expect("matches")
        );
        assert!(
            doc.matches(b, "[data-sparklemotion-valid][data-sparklemotion-optional]")
                .expect("matches")
        );
    }

    #[test]
    fn placeholder_shown_follows_the_value() {
        let mut doc = doc("<input id=a placeholder=hint>");
        let a = doc.element_by_id("a").expect("exists");
        assert!(
            doc.matches(a, "[data-sparklemotion-placeholder-shown]")
                .expect("matches")
        );
        doc.set_attribute(a, "value", "x").expect("sets");
        doc.resolve(0.0).expect("resolves");
        assert!(
            !doc.matches(a, "[data-sparklemotion-placeholder-shown]")
                .expect("matches")
        );
    }

    #[test]
    fn user_validity_waits_for_interaction() {
        let mut doc = doc("<input id=a required>");
        let a = doc.element_by_id("a").expect("exists");
        assert!(
            !doc.matches(a, "[data-sparklemotion-user-invalid]")
                .expect("matches")
        );
        assert!(doc.mark_interacted(a));
        assert!(!doc.mark_interacted(a), "already recorded");
        doc.resolve(0.0).expect("resolves");
        assert!(
            doc.matches(a, "[data-sparklemotion-user-invalid]")
                .expect("matches")
        );
        assert!(
            !doc.matches(a, "[data-sparklemotion-user-valid]")
                .expect("matches")
        );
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
        assert!(
            !doc.matches(a, "[data-sparklemotion-invalid]")
                .expect("matches")
        );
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
