//! Text fields: the input method's view of the focused field, and its editing actions.
//!
//! The OS input method speaks UTF-16 offsets; the engine's fields are UTF-8. Every offset is
//! converted here with `domain::utf16`, which never splits a character.

use std::ops::Range;

use gpui::{
    Bounds, ClipboardItem, Context, EntityInputHandler, Pixels, UTF16Selection, Window, point, px,
    size,
};

use crate::adapters::secondary::engine::{CaretMove, TextEdit};
use crate::domain::utf16;

use super::HtmlDocument;
use super::events;
use super::keys::{
    Backspace, Cut, Delete, DeleteWordLeft, DeleteWordRight, Down, Left, LineEnd, LineStart,
    Newline, Paste, Right, SelectAll, SelectDown, SelectLeft, SelectLineEnd, SelectLineStart,
    SelectRight, SelectUp, SelectWordLeft, SelectWordRight, TextEnd, TextStart, Up, WordLeft,
    WordRight,
};

impl HtmlDocument {
    /// Applies an edit to the focused field and calls the `input` handlers when it changed.
    fn edit_field(&self, edit: TextEdit, window: &mut Window, cx: &mut Context<'_, Self>) {
        let deliveries = self
            .model
            .update(cx, |model, cx| model.edit_field(edit, cx));
        events::deliver(deliveries, window, cx);
    }

    fn move_caret(
        &self,
        to: CaretMove,
        select: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.edit_field(TextEdit::Move { to, select }, window, cx);
    }

    pub(super) fn on_backspace(
        &mut self,
        _: &Backspace,
        w: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.edit_field(TextEdit::Backspace, w, cx);
    }

    pub(super) fn on_delete(&mut self, _: &Delete, w: &mut Window, cx: &mut Context<'_, Self>) {
        self.edit_field(TextEdit::Delete, w, cx);
    }

    pub(super) fn on_delete_word_left(
        &mut self,
        _: &DeleteWordLeft,
        w: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.edit_field(TextEdit::BackspaceWord, w, cx);
    }

    pub(super) fn on_delete_word_right(
        &mut self,
        _: &DeleteWordRight,
        w: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.edit_field(TextEdit::DeleteWord, w, cx);
    }

    pub(super) fn on_left(&mut self, _: &Left, w: &mut Window, cx: &mut Context<'_, Self>) {
        self.move_caret(CaretMove::Left, false, w, cx);
    }

    pub(super) fn on_right(&mut self, _: &Right, w: &mut Window, cx: &mut Context<'_, Self>) {
        self.move_caret(CaretMove::Right, false, w, cx);
    }

    pub(super) fn on_up(&mut self, _: &Up, w: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.step(true, w, cx) {
            self.move_caret(CaretMove::Up, false, w, cx);
        }
    }

    pub(super) fn on_down(&mut self, _: &Down, w: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.step(false, w, cx) {
            self.move_caret(CaretMove::Down, false, w, cx);
        }
    }

    /// Steps a focused number field. Returns false when the field is not one.
    fn step(&self, up: bool, window: &mut Window, cx: &mut Context<'_, Self>) -> bool {
        let stepped = self.model.update(cx, |model, cx| model.step_field(up, cx));
        let Some(deliveries) = stepped else {
            return false;
        };
        events::deliver(deliveries, window, cx);
        true
    }

    pub(super) fn on_word_left(
        &mut self,
        _: &WordLeft,
        w: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.move_caret(CaretMove::WordLeft, false, w, cx);
    }

    pub(super) fn on_word_right(
        &mut self,
        _: &WordRight,
        w: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.move_caret(CaretMove::WordRight, false, w, cx);
    }

    pub(super) fn on_line_start(
        &mut self,
        _: &LineStart,
        w: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.move_caret(CaretMove::LineStart, false, w, cx);
    }

    pub(super) fn on_line_end(&mut self, _: &LineEnd, w: &mut Window, cx: &mut Context<'_, Self>) {
        self.move_caret(CaretMove::LineEnd, false, w, cx);
    }

    pub(super) fn on_text_start(
        &mut self,
        _: &TextStart,
        w: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.move_caret(CaretMove::TextStart, false, w, cx);
    }

    pub(super) fn on_text_end(&mut self, _: &TextEnd, w: &mut Window, cx: &mut Context<'_, Self>) {
        self.move_caret(CaretMove::TextEnd, false, w, cx);
    }

    pub(super) fn on_select_left(
        &mut self,
        _: &SelectLeft,
        w: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.move_caret(CaretMove::Left, true, w, cx);
    }

    pub(super) fn on_select_right(
        &mut self,
        _: &SelectRight,
        w: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.move_caret(CaretMove::Right, true, w, cx);
    }

    pub(super) fn on_select_up(
        &mut self,
        _: &SelectUp,
        w: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.move_caret(CaretMove::Up, true, w, cx);
    }

    pub(super) fn on_select_down(
        &mut self,
        _: &SelectDown,
        w: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.move_caret(CaretMove::Down, true, w, cx);
    }

    pub(super) fn on_select_word_left(
        &mut self,
        _: &SelectWordLeft,
        w: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.move_caret(CaretMove::WordLeft, true, w, cx);
    }

    pub(super) fn on_select_word_right(
        &mut self,
        _: &SelectWordRight,
        w: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.move_caret(CaretMove::WordRight, true, w, cx);
    }

    pub(super) fn on_select_line_start(
        &mut self,
        _: &SelectLineStart,
        w: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.move_caret(CaretMove::LineStart, true, w, cx);
    }

    pub(super) fn on_select_line_end(
        &mut self,
        _: &SelectLineEnd,
        w: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.move_caret(CaretMove::LineEnd, true, w, cx);
    }

    pub(super) fn on_select_all(
        &mut self,
        _: &SelectAll,
        w: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.edit_field(TextEdit::SelectAll, w, cx);
    }

    /// The focused field's selected text.
    fn field_selection_text(&self, cx: &Context<'_, Self>) -> Option<String> {
        let state = self.model.read(cx).field_state()?;
        // As in browsers, a password cannot be copied or cut.
        if state.masked {
            return None;
        }
        let text = state.value.get(state.selection)?;
        (!text.is_empty()).then(|| text.to_owned())
    }

    pub(super) fn on_copy_text(
        &mut self,
        _: &super::keys::CopyText,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(text) = self.field_selection_text(cx) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    pub(super) fn on_cut(&mut self, _: &Cut, w: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(text) = self.field_selection_text(cx) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.edit_field(TextEdit::Backspace, w, cx);
        }
    }

    pub(super) fn on_paste(&mut self, _: &Paste, w: &mut Window, cx: &mut Context<'_, Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        if let Some(text) = text {
            // A single-line field takes pasted text on one line.
            let single = self
                .model
                .read(cx)
                .field_state()
                .is_some_and(|s| !s.multiline);
            let text = if single {
                text.replace(['\n', '\r'], " ")
            } else {
                text
            };
            self.edit_field(TextEdit::Insert(text), w, cx);
        }
    }

    pub(super) fn on_newline(&mut self, _: &Newline, w: &mut Window, cx: &mut Context<'_, Self>) {
        let deliveries = self.model.update(cx, |model, cx| model.field_enter(cx));
        events::deliver(deliveries, w, cx);
    }
}

impl EntityInputHandler for HtmlDocument {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Option<String> {
        let state = self.model.read(cx).field_state()?;
        let bytes = utf16::byte_range(&state.value, &range);
        actual.replace(utf16::utf16_range(&state.value, &bytes));
        state.value.get(bytes).map(str::to_owned)
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Option<UTF16Selection> {
        let state = self.model.read(cx).field_state()?;
        Some(UTF16Selection {
            range: utf16::utf16_range(&state.value, &state.selection),
            reversed: false,
        })
    }

    fn text_length_utf16(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> Option<usize> {
        let state = self.model.read(cx).field_state()?;
        Some(utf16::utf16_offset(&state.value, state.value.len()))
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(state) = self.model.read(cx).field_state() else {
            return;
        };
        let bytes = utf16::byte_range(&state.value, &range);
        self.edit_field(TextEdit::Select(bytes), window, cx);
    }

    fn marked_text_range(
        &self,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Option<Range<usize>> {
        let state = self.model.read(cx).field_state()?;
        let composition = state.composition?;
        Some(utf16::utf16_range(&state.value, &composition))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.edit_field(TextEdit::CommitCompose, window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(state) = self.model.read(cx).field_state() else {
            return;
        };
        // Typing replaces the composition or the selection; an explicit range other than the
        // composition is selected first.
        if let Some(range) = range {
            let bytes = utf16::byte_range(&state.value, &range);
            if state.composition.as_ref() != Some(&bytes) {
                if state.composition.is_some() {
                    self.edit_field(
                        TextEdit::Compose {
                            text: String::new(),
                            cursor: None,
                        },
                        window,
                        cx,
                    );
                }
                self.edit_field(TextEdit::Select(bytes), window, cx);
            }
        }
        self.edit_field(TextEdit::Insert(text.to_owned()), window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(state) = self.model.read(cx).field_state() else {
            return;
        };
        if let Some(range) = range
            && state.composition.is_none()
        {
            let bytes = utf16::byte_range(&state.value, &range);
            self.edit_field(TextEdit::Select(bytes), window, cx);
        }
        // The cursor inside the composition, as bytes of the composition text.
        let cursor = selected.map(|s| utf16::byte_range(text, &s));
        self.edit_field(
            TextEdit::Compose {
                text: text.to_owned(),
                cursor,
            },
            window,
            cx,
        );
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        element: Bounds<Pixels>,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Option<Bounds<Pixels>> {
        let model = self.model.read(cx);
        let state = model.field_state()?;
        let bytes = utf16::byte_range(&state.value, &range);
        let rect = model.field_bounds(bytes)?;
        Some(Bounds::new(
            point(
                element.origin.x + px(rect.origin.x.0),
                element.origin.y + px(rect.origin.y.0),
            ),
            size(px(rect.size.width.0), px(rect.size.height.0)),
        ))
    }

    fn character_index_for_point(
        &mut self,
        _: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<'_, Self>,
    ) -> Option<usize> {
        None
    }
}
