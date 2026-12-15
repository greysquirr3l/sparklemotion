//! `<input type=password>`: the field shows one bullet per character of its value.
//!
//! Blitz lays out and paints a password field's editor text like any other field's, so the
//! editor holds the mask and the engine keeps the value beside it. Everything that shows or
//! measures the text (painting, [`text_field`](EngineDocument::text_field), the IME, caret
//! geometry, copy) sees only the mask, with offsets into it; the value is read through
//! [`control_value`](EngineDocument::control_value), which form submission and validation use.
//! Each character is one bullet, so an edit maps onto the value by character index. As in
//! browsers, IME composition is off in a password field.

use std::collections::{BTreeMap, BTreeSet};

use crate::domain::ids::NodeId;

use super::document::EngineDocument;
use super::error::EngineError;
use super::query::blitz_id;
use super::text_input::TextEdit;

/// The character shown for each character of a password.
const BULLET: char = '\u{2022}';

/// The values of the password fields, keyed by field.
#[derive(Debug, Default)]
pub(super) struct Secrets(BTreeMap<NodeId, String>);

impl Secrets {
    pub(super) fn get(&self, node: NodeId) -> Option<&str> {
        self.0.get(&node).map(String::as_str)
    }

    pub(super) fn forget(&mut self, ids: &BTreeSet<NodeId>) {
        self.0.retain(|id, _| !ids.contains(id));
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The mask of `text`: one bullet per character.
fn mask(text: &str) -> String {
    text.chars().map(|_| BULLET).collect()
}

/// The character index of a byte offset into a mask.
const fn mask_chars(bytes: usize) -> usize {
    bytes / BULLET.len_utf8()
}

/// The byte offset of character `index` of `text`, or its length past the end.
fn byte_of(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(b, _)| b)
}

/// Replaces characters `from..to` of `text` with `with`.
fn splice(text: &mut String, from: usize, to: usize, with: &str) {
    let start = byte_of(text, from);
    let end = byte_of(text, to.max(from));
    text.replace_range(start..end, with);
}

impl EngineDocument {
    fn is_password(&self, node: NodeId) -> bool {
        self.is_text_field(node)
            && self
                .attribute(node, "type")
                .ok()
                .flatten()
                .is_some_and(|t| t.trim().eq_ignore_ascii_case("password"))
    }

    /// The text in a field's editor.
    fn editor_text(&self, node: NodeId) -> Option<String> {
        let n = self.doc.get_node(blitz_id(node))?;
        Some(
            n.element_data()?
                .text_input_data()?
                .editor
                .raw_text()
                .to_owned(),
        )
    }

    /// Replaces a field's editor text with `text`, caret at the end.
    fn set_editor_text(&mut self, node: NodeId, text: &str) -> Result<(), EngineError> {
        let id = blitz_id(node);
        self.guard_mut("mask_password", |doc| {
            doc.with_text_input(id, |mut driver| {
                driver.select_all();
                driver.insert_or_replace_selection(text);
            });
        })
    }

    /// Brings one field's mask up to date: masks a password field whose editor holds its value
    /// (new, or `value` just set), and puts the value back in a field that stopped being one.
    /// Returns true when the editor text changed.
    pub(super) fn sync_password(
        &mut self,
        node: NodeId,
        value_set: bool,
    ) -> Result<bool, EngineError> {
        let tracked = self.secrets.get(node).is_some();
        if !self.is_password(node) {
            let Some(value) = self.secrets.0.remove(&node) else {
                return Ok(false);
            };
            if !value_set {
                self.set_editor_text(node, &value)?;
            }
            return Ok(true);
        }
        if tracked && !value_set {
            return Ok(false);
        }
        let Some(value) = self.editor_text(node) else {
            return Ok(false);
        };
        self.set_editor_text(node, &mask(&value))?;
        self.secrets.0.insert(node, value);
        Ok(true)
    }

    /// Masks every password field the last layout gave an editor. Returns true when one was
    /// masked, so layout must run again.
    pub(super) fn mask_new_passwords(&mut self) -> Result<bool, EngineError> {
        let mut masked = false;
        for node in self.query_selector_all("input")? {
            if self.secrets.get(node).is_none() && self.is_password(node) {
                masked |= self.sync_password(node, false)?;
            }
        }
        Ok(masked)
    }

    /// An edit to a password field: the editor gets the mask of any inserted text and the value
    /// gets the text, at the same character positions. Returns true when the value changed.
    pub(super) fn edit_password(
        &mut self,
        node: NodeId,
        edit: TextEdit,
    ) -> Result<bool, EngineError> {
        let Some(before) = self.text_field(node) else {
            return Ok(false);
        };
        let (from, to) = (
            mask_chars(before.selection.start),
            mask_chars(before.selection.end),
        );
        let shown = mask_chars(before.value.len());
        let edit = match edit {
            TextEdit::Compose { text: _, cursor: _ } | TextEdit::CommitCompose => return Ok(false),
            TextEdit::Insert(text) => {
                self.apply_edit(node, TextEdit::Insert(mask(&text)))?;
                if let Some(value) = self.secrets.0.get_mut(&node) {
                    splice(value, from, to, &text);
                }
                return Ok(true);
            }
            other => other,
        };
        self.apply_edit(node, edit)?;
        let Some(after) = self.text_field(node) else {
            return Ok(false);
        };
        // Every other edit only deletes, and leaves the caret where the deleted run began.
        let removed = shown.saturating_sub(mask_chars(after.value.len()));
        if removed == 0 {
            return Ok(false);
        }
        let at = mask_chars(after.selection.start);
        if let Some(value) = self.secrets.0.get_mut(&node) {
            splice(value, at, at.saturating_add(removed), "");
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::{BULLET, splice};
    use crate::adapters::secondary::engine::{CaretMove, EngineDocument, EngineOptions, TextEdit};

    fn field(html: &str) -> (EngineDocument, crate::domain::ids::NodeId) {
        let mut doc = EngineDocument::from_html(html, EngineOptions::default()).expect("parses");
        doc.resolve(0.0).expect("resolves");
        let f = doc.element_by_id("f").expect("exists");
        (doc, f)
    }

    fn shown(doc: &EngineDocument, f: crate::domain::ids::NodeId) -> String {
        doc.text_field(f).expect("a field").value
    }

    #[test]
    fn splice_works_on_characters() {
        let mut s = "a日b".to_owned();
        splice(&mut s, 1, 2, "xy");
        assert_eq!(s, "axyb");
        splice(&mut s, 3, 9, "");
        assert_eq!(s, "axy");
    }

    #[test]
    fn a_password_shows_bullets_and_keeps_its_value() {
        let (doc, f) = field("<input id=f type=password value=s3cr\u{e9}t>");
        let state = doc.text_field(f).expect("a field");
        assert_eq!(state.value, BULLET.to_string().repeat(6));
        assert!(state.masked);
        assert_eq!(doc.control_value(f).as_deref(), Some("s3cr\u{e9}t"));
    }

    #[test]
    fn typing_and_deleting_edit_the_value_at_the_caret() {
        let (mut doc, f) = field("<input id=f type=password value=abcd>");
        doc.edit_text(
            f,
            TextEdit::Move {
                to: CaretMove::TextStart,
                select: false,
            },
        )
        .expect("moves");
        doc.edit_text(
            f,
            TextEdit::Move {
                to: CaretMove::Right,
                select: false,
            },
        )
        .expect("moves");
        assert!(
            doc.edit_text(f, TextEdit::Insert("日本".into()))
                .expect("types")
        );
        assert_eq!(doc.control_value(f).as_deref(), Some("a日本bcd"));
        assert!(doc.edit_text(f, TextEdit::Backspace).expect("deletes"));
        assert!(doc.edit_text(f, TextEdit::Delete).expect("deletes"));
        assert_eq!(doc.control_value(f).as_deref(), Some("a日cd"));
        doc.edit_text(f, TextEdit::SelectAll).expect("selects");
        assert!(doc.edit_text(f, TextEdit::Backspace).expect("deletes"));
        assert_eq!(doc.control_value(f).as_deref(), Some(""));
        assert_eq!(shown(&doc, f), "");
    }

    #[test]
    fn composition_is_off_in_a_password_field() {
        let (mut doc, f) = field("<input id=f type=password>");
        let compose = TextEdit::Compose {
            text: "に".into(),
            cursor: None,
        };
        assert!(!doc.edit_text(f, compose).expect("ignored"));
        assert_eq!(shown(&doc, f), "");
    }

    #[test]
    fn setting_the_value_masks_it_and_a_type_change_reveals_it() {
        let (mut doc, f) = field("<input id=f type=password>");
        doc.set_attribute(f, "value", "hunter2").expect("sets");
        assert_eq!(shown(&doc, f), BULLET.to_string().repeat(7));
        assert_eq!(doc.control_value(f).as_deref(), Some("hunter2"));
        doc.set_attribute(f, "type", "text").expect("sets");
        assert_eq!(shown(&doc, f), "hunter2");
        assert!(!doc.text_field(f).expect("a field").masked);
        doc.set_attribute(f, "type", "password").expect("sets");
        assert_eq!(shown(&doc, f), BULLET.to_string().repeat(7));
        assert_eq!(doc.control_value(f).as_deref(), Some("hunter2"));
    }

    #[test]
    fn a_removed_field_forgets_its_value() {
        let (mut doc, f) = field("<div><input id=f type=password value=x></div>");
        assert!(!doc.secrets.is_empty());
        doc.remove(f).expect("removes");
        assert!(doc.secrets.is_empty());
    }
}
