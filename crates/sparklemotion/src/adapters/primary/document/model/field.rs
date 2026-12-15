//! Editing the focused text field: edits, the events they fire, and caret placement.

use std::ops::Range;

use gpui::Context;

use crate::adapters::secondary::engine::{TextEdit, TextFieldState};
use crate::domain::geometry::{Point, Rect};
use crate::domain::ids::NodeId;

use super::super::events::{DomEvent, DomEventKind, Handler};
use super::DocumentModel;

/// The field being edited and its value when it took focus, for `change`.
#[derive(Debug, Default)]
pub(in crate::adapters::primary::document) struct Editing {
    field: Option<(NodeId, String)>,
    /// The field a press landed in, for selecting by dragging.
    pressed: Option<NodeId>,
}

impl DocumentModel {
    /// The focused element when it is a text field.
    pub(in crate::adapters::primary::document) fn focused_field(&self) -> Option<NodeId> {
        self.focused().filter(|n| self.engine.is_text_field(*n))
    }

    /// The focused text field's state.
    pub(in crate::adapters::primary::document) fn field_state(&self) -> Option<TextFieldState> {
        self.engine.text_field(self.focused_field()?)
    }

    /// The box of a byte range of the focused field, in document CSS pixels.
    pub(in crate::adapters::primary::document) fn field_bounds(
        &self,
        range: Range<usize>,
    ) -> Option<Rect> {
        self.engine.text_field_bounds(self.focused_field()?, range)
    }

    /// Applies an edit to the focused field. Returns the `input` handlers to call when the value
    /// changed.
    pub(in crate::adapters::primary::document) fn edit_field(
        &mut self,
        edit: TextEdit,
        cx: &mut Context<'_, Self>,
    ) -> Vec<(Handler, DomEvent)> {
        let Some(field) = self.focused_field() else {
            return Vec::new();
        };
        let result = self.edit(cx, |engine| engine.edit_text(field, edit));
        match result {
            Ok(true) => {
                self.suggest(field, cx);
                self.handlers
                    .deliveries(&self.engine, &DomEventKind::Input, field, None)
            }
            Ok(false) => Vec::new(),
            Err(error) => {
                Self::report(Err(error), cx);
                Vec::new()
            }
        }
    }

    /// Up or Down in a number field steps its value, firing `input`. `None` when the focused
    /// field is not a number field, so the key moves the caret instead.
    pub(in crate::adapters::primary::document) fn step_field(
        &mut self,
        up: bool,
        cx: &mut Context<'_, Self>,
    ) -> Option<Vec<(Handler, DomEvent)>> {
        let field = self.focused_field()?;
        let value = self.engine.stepped_value(field, up)?;
        let mut out = self.edit_field(TextEdit::SelectAll, cx);
        out.extend(self.edit_field(TextEdit::Insert(value), cx));
        Some(out)
    }

    /// Enter in the focused field: a new line in a text area; in an input, `change` and the
    /// submission of its form.
    pub(in crate::adapters::primary::document) fn field_enter(
        &mut self,
        cx: &mut Context<'_, Self>,
    ) -> Vec<(Handler, DomEvent)> {
        let Some(state) = self.field_state() else {
            return Vec::new();
        };
        if state.multiline {
            return self.edit_field(TextEdit::Insert("\n".to_owned()), cx);
        }
        let Some(field) = self.focused_field() else {
            return Vec::new();
        };
        let value = self.engine.control_value(field).unwrap_or_default();
        let mut out = self.changed(field, &value);
        if let Some(form) = self.form_of(field) {
            out.extend(self.submit(form, None));
        }
        out
    }

    /// The `change` handlers for `field` when its value differs from the one it had when it
    /// took focus (or was last committed), and marks this value as committed.
    fn changed(&mut self, field: NodeId, value: &str) -> Vec<(Handler, DomEvent)> {
        let Some((node, committed)) = &mut self.editing.field else {
            return Vec::new();
        };
        if *node != field || committed == value {
            return Vec::new();
        }
        value.clone_into(committed);
        // A value the user changed and committed is judged by `:user-valid` from now on.
        self.interacted(field);
        self.handlers
            .deliveries(&self.engine, &DomEventKind::Change, field, None)
    }

    /// Focus moved from `old` to `new`: a field that lost focus with a new value fires
    /// `change`, and a field that gained it remembers its value.
    pub(super) fn field_focus_moved(&mut self, old: Option<NodeId>, new: Option<NodeId>) {
        self.close_suggestions_except(new);
        if let Some(old) = old
            && self.engine.is_text_field(old)
            && let Some(value) = self.engine.control_value(old)
        {
            let events = self.changed(old, &value);
            self.queue(events);
        }
        // The control value, not the shown text, so a password's change is seen.
        self.editing.field = new
            .filter(|n| self.engine.is_text_field(*n))
            .and_then(|n| self.engine.control_value(n).map(|v| (n, v)));
    }

    /// A press at `point` on `hit`: in a text field it places the caret.
    pub(super) fn field_press(&mut self, hit: NodeId, point: Point, cx: &mut Context<'_, Self>) {
        if !self.engine.is_text_field(hit) {
            self.editing.pressed = None;
            return;
        }
        self.editing.pressed = Some(hit);
        let result = self.edit(cx, |engine| {
            engine.edit_text(
                hit,
                TextEdit::PlacePoint {
                    at: point,
                    extend: false,
                },
            )
        });
        Self::report(result.map(drop), cx);
    }

    /// A drag to `point` that started in a text field extends its selection. Returns false
    /// when the press was not in a field.
    pub(super) fn field_drag(&mut self, point: Point, cx: &mut Context<'_, Self>) -> bool {
        let Some(field) = self.editing.pressed else {
            return false;
        };
        let result = self.edit(cx, |engine| {
            engine.edit_text(
                field,
                TextEdit::PlacePoint {
                    at: point,
                    extend: true,
                },
            )
        });
        Self::report(result.map(drop), cx);
        true
    }

    /// The press is over.
    pub(super) const fn field_release(&mut self) {
        self.editing.pressed = None;
    }
}
