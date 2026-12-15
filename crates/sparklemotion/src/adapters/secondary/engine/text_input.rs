//! Editing the text of `<input>` and `<textarea>` elements.
//!
//! Blitz keeps each text field's value, selection and IME composition in a Parley editor and
//! paints it; these calls drive that editor. Offsets are UTF-8 byte offsets into the value;
//! the document view converts the IME's UTF-16 offsets at its boundary (`domain::utf16`).

use std::ops::Range;

use crate::domain::geometry::{Point, Rect};
use crate::domain::ids::NodeId;

use super::document::EngineDocument;
use super::error::EngineError;
use super::query::blitz_id;

/// The number of characters a text control holds when its attribute says nothing: Chrome's
/// default for the `size` of an input and the `cols` of a textarea.
const DEFAULT_CHARACTERS: usize = 20;

/// The most characters a text control may be told to hold. Chrome takes a larger number as
/// no number at all.
const MAX_CHARACTERS: usize = 0x7fff_ffff;

/// The room a textarea keeps for its scrollbar, as Chrome does: fifteen pixels on Windows
/// and Linux, sixteen on macOS.
const SCROLLBAR_WIDTH: f32 = if cfg!(target_os = "macos") {
    16.0
} else {
    15.0
};

/// The number of characters an attribute asks for, as the HTML rules for parsing
/// non-negative integers read it: the leading digits of the text, and twenty when there are
/// none, or when they are zero or more than the most a control may hold.
///
/// Chrome reads the `size` of an input and the `cols` of a textarea this way, and takes
/// twenty for a control that says nothing or says something it cannot read.
fn parse_characters(text: &str) -> usize {
    let text = text.trim();
    // The rules allow a plus sign before the digits.
    let text = text.strip_prefix('+').unwrap_or(text).trim_start();
    let digits: String = text.chars().take_while(char::is_ascii_digit).collect();
    match digits.parse::<usize>() {
        Ok(value) if value > 0 && value <= MAX_CHARACTERS => value,
        _ => DEFAULT_CHARACTERS,
    }
}

/// Where a caret move goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaretMove {
    /// One character back.
    Left,
    /// One character forward.
    Right,
    /// To the start of the word before.
    WordLeft,
    /// To the end of the word after.
    WordRight,
    /// One line up.
    Up,
    /// One line down.
    Down,
    /// The start of the line.
    LineStart,
    /// The end of the line.
    LineEnd,
    /// The start of the text.
    TextStart,
    /// The end of the text.
    TextEnd,
}

/// One edit to a text field.
#[derive(Debug, Clone, PartialEq)]
pub enum TextEdit {
    /// Replaces the selection (or the composition) with text, ending any composition.
    Insert(String),
    /// Deletes the selection, or the character before the caret.
    Backspace,
    /// Deletes the selection, or the character after the caret.
    Delete,
    /// Deletes the selection, or the word before the caret.
    BackspaceWord,
    /// Deletes the selection, or the word after the caret.
    DeleteWord,
    /// Moves the caret, extending the selection when `select` is set.
    Move {
        /// Where to.
        to: CaretMove,
        /// Extend the selection instead of collapsing it.
        select: bool,
    },
    /// Selects the whole value.
    SelectAll,
    /// Selects a byte range of the value.
    Select(Range<usize>),
    /// Sets the IME composition (marked text) at the selection, with its own cursor as a byte
    /// range inside the composition text.
    Compose {
        /// The composition text; empty clears it.
        text: String,
        /// The cursor inside it.
        cursor: Option<Range<usize>>,
    },
    /// Keeps the composition's text as typed text and ends the composition.
    CommitCompose,
    /// Places the caret at a point (viewport CSS pixels), or extends the selection to it.
    PlacePoint {
        /// The point.
        at: Point,
        /// Extend the selection instead of moving the caret.
        extend: bool,
    },
}

/// A text field's editing state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextFieldState {
    /// The text the field shows: its value, or a password's mask.
    pub value: String,
    /// The selection as a byte range (empty for a caret).
    pub selection: Range<usize>,
    /// The IME composition as a byte range, while composing.
    pub composition: Option<Range<usize>>,
    /// `<textarea>` rather than `<input>`.
    pub multiline: bool,
    /// A password field: `value` is its mask, one bullet per character, and offsets are into
    /// the mask. The value itself is [`EngineDocument::control_value`].
    pub masked: bool,
}

/// Where a field's text starts, in viewport CSS pixels: its content box less its text scroll.
fn text_origin(node: &blitz_dom::Node) -> Option<Point> {
    let input = node.element_data()?.text_input_data()?;
    let layout = node.final_layout();
    let at = node.absolute_position(0.0, 0.0);
    let x = at.x + layout.border.left + layout.padding.left;
    let y = at.y + layout.border.top + layout.padding.top;
    let (dx, dy) = if input.is_multiline {
        (0.0, -input.scroll_offset)
    } else {
        (-input.scroll_offset, 0.0)
    };
    Some(Point::new(
        crate::domain::geometry::Px(x + dx),
        crate::domain::geometry::Px(y + dy),
    ))
}

impl EngineDocument {
    /// True when the element is a text field (`<input>` of a text type, or `<textarea>`).
    #[must_use]
    pub fn is_text_field(&self, node: NodeId) -> bool {
        self.doc
            .get_node(blitz_id(node))
            .and_then(blitz_dom::Node::element_data)
            .is_some_and(|e| e.text_input_data().is_some())
    }

    /// The editing state of a text field, or `None` for anything else.
    #[must_use]
    pub fn text_field(&self, node: NodeId) -> Option<TextFieldState> {
        let input = self
            .doc
            .get_node(blitz_id(node))?
            .element_data()?
            .text_input_data()?;
        let editor = &input.editor;
        Some(TextFieldState {
            value: editor.raw_text().to_owned(),
            selection: editor.raw_selection().text_range(),
            composition: editor.raw_compose().clone(),
            multiline: input.is_multiline,
            masked: self.secrets.get(node).is_some(),
        })
    }

    /// Applies an edit to a text field. Returns true when the value changed.
    ///
    /// ```
    /// # #[cfg(feature = "document")]
    /// # {
    /// use sparklemotion::adapters::secondary::engine::{EngineDocument, EngineOptions, TextEdit};
    ///
    /// let mut doc = EngineDocument::from_html("<input id=f value=ab>", EngineOptions::default())
    ///     .expect("parses");
    /// doc.resolve(0.0).expect("resolves");
    /// let f = doc.element_by_id("f").expect("exists");
    /// doc.edit_text(f, TextEdit::SelectAll).expect("selects");
    /// assert!(doc.edit_text(f, TextEdit::Insert("日本".into())).expect("types"));
    /// assert_eq!(doc.text_field(f).map(|s| s.value).as_deref(), Some("日本"));
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`] or [`EngineError::NotAnElement`], and the errors of
    /// a document whose engine panicked. An element that is not a text field is left alone.
    pub fn edit_text(&mut self, node: NodeId, edit: TextEdit) -> Result<bool, EngineError> {
        self.element(node)?;
        if self.secrets.get(node).is_some() {
            return self.edit_password(node, edit);
        }
        let before = self.text_field(node).map(|s| s.value);
        self.apply_edit(node, edit)?;
        let after = self.text_field(node).map(|s| s.value);
        Ok(before != after)
    }

    /// Applies an edit to a field's editor as it is.
    pub(super) fn apply_edit(&mut self, node: NodeId, edit: TextEdit) -> Result<(), EngineError> {
        let id = blitz_id(node);
        let origin = self.doc.get_node(id).and_then(text_origin);
        let scale = self.doc.viewport().scale().max(f32::MIN_POSITIVE);
        self.guard_mut("edit_text", |doc| {
            doc.with_text_input(id, |mut driver| match edit {
                TextEdit::Insert(text) => {
                    if driver.editor.is_composing() {
                        driver.clear_compose();
                    }
                    driver.insert_or_replace_selection(&text);
                }
                TextEdit::Backspace => driver.backdelete(),
                TextEdit::Delete => driver.delete(),
                TextEdit::BackspaceWord => driver.backdelete_word(),
                TextEdit::DeleteWord => driver.delete_word(),
                TextEdit::SelectAll => driver.select_all(),
                TextEdit::Select(range) => {
                    let text = driver.editor.raw_text();
                    let len = text.len();
                    let fit = |v: usize| {
                        let mut v = v.min(len);
                        while !text.is_char_boundary(v) {
                            v = v.saturating_sub(1);
                        }
                        v
                    };
                    let (start, end) = (fit(range.start), fit(range.end));
                    driver.select_byte_range(start, end);
                }
                TextEdit::Compose { text, cursor } => {
                    if text.is_empty() {
                        driver.clear_compose();
                    } else {
                        driver.set_compose(&text, cursor.map(|c| (c.start, c.end)));
                    }
                }
                TextEdit::CommitCompose => driver.finish_compose(),
                TextEdit::PlacePoint { at, extend } => {
                    if let Some(origin) = origin {
                        let x = (at.x.0 - origin.x.0) * scale;
                        let y = (at.y.0 - origin.y.0) * scale;
                        if extend {
                            driver.extend_selection_to_point(x, y);
                        } else {
                            driver.move_to_point(x, y);
                        }
                    }
                }
                TextEdit::Move { to, select } => match (to, select) {
                    (CaretMove::Left, false) => driver.move_left(),
                    (CaretMove::Left, true) => driver.select_left(),
                    (CaretMove::Right, false) => driver.move_right(),
                    (CaretMove::Right, true) => driver.select_right(),
                    (CaretMove::WordLeft, false) => driver.move_word_left(),
                    (CaretMove::WordLeft, true) => driver.select_word_left(),
                    (CaretMove::WordRight, false) => driver.move_word_right(),
                    (CaretMove::WordRight, true) => driver.select_word_right(),
                    (CaretMove::Up, false) => driver.move_up(),
                    (CaretMove::Up, true) => driver.select_up(),
                    (CaretMove::Down, false) => driver.move_down(),
                    (CaretMove::Down, true) => driver.select_down(),
                    (CaretMove::LineStart, false) => driver.move_to_line_start(),
                    (CaretMove::LineStart, true) => driver.select_to_line_start(),
                    (CaretMove::LineEnd, false) => driver.move_to_line_end(),
                    (CaretMove::LineEnd, true) => driver.select_to_line_end(),
                    (CaretMove::TextStart, false) => driver.move_to_text_start(),
                    (CaretMove::TextStart, true) => driver.select_to_text_start(),
                    (CaretMove::TextEnd, false) => driver.move_to_text_end(),
                    (CaretMove::TextEnd, true) => driver.select_to_text_end(),
                },
            });
        })?;
        self.keep_caret_visible(node);
        Ok(())
    }

    /// Scrolls a field's text so its caret stays inside the content box.
    fn keep_caret_visible(&mut self, node: NodeId) {
        if let Some(n) = self.doc.get_node_mut(blitz_id(node)) {
            let layout = n.final_layout();
            let (w, h) = (layout.content_box_width(), layout.content_box_height());
            if let Some(input) = n.element_data_mut().and_then(|e| e.text_input_data_mut()) {
                input.clamp_scroll_offset(w, h);
            }
        }
    }

    /// The box of a byte range of a field's value, in viewport CSS pixels: the caret's box for
    /// an empty range, and the first line's box otherwise. For placing an input method's
    /// candidate window.
    #[must_use]
    pub fn text_field_bounds(&self, node: NodeId, range: Range<usize>) -> Option<Rect> {
        let n = self.doc.get_node(blitz_id(node))?;
        let origin = text_origin(n)?;
        let editor = &n.element_data()?.text_input_data()?.editor;
        let layout = editor.try_layout()?;
        let scale = editor.get_scale().max(f32::MIN_POSITIVE);
        let selection = parley::Selection::new(
            parley::Cursor::from_byte_index(layout, range.start, parley::Affinity::Downstream),
            parley::Cursor::from_byte_index(layout, range.end, parley::Affinity::Upstream),
        );
        let b = if range.is_empty() {
            selection.focus().geometry(layout, 1.0)
        } else {
            selection.geometry(layout).first().map(|(b, _)| *b)?
        };
        #[expect(clippy::cast_possible_truncation, reason = "layout values fit f32")]
        let at = |v: f64| v as f32 / scale;
        Some(Rect::from_xywh(
            origin.x.0 + at(b.x0),
            origin.y.0 + at(b.y0),
            at(b.x1 - b.x0),
            at(b.y1 - b.y0),
        ))
    }
}

impl EngineDocument {
    /// The line height the font of a text control reports: the height of one of its lines.
    /// `None` when the control has no font, or no face of that font is there.
    ///
    /// This is what `line-height: normal` means, and what the cascade cannot work out: Stylo's
    /// servo build has no font metrics, so the computed line height is nothing and the `lh` unit
    /// is zero. The engine works the height out of the font itself, so it does not depend on the
    /// control having been laid out (see `size_text_controls`).
    #[must_use]
    pub fn field_line_height(&self, node: NodeId) -> Option<f32> {
        let n = self.doc.get_node(blitz_id(node))?;
        let styles = n.primary_styles()?;
        let font = styles.get_font();
        super::fonts::normal_line_height(&mut self.font_ctx.borrow_mut(), font)
    }

    /// The distance from a text control's bottom border edge to the baseline of the text in
    /// it: the padding and the border below the content, and the space the text's lines take
    /// below the first line's baseline.
    ///
    /// Chrome gives a text control an inline baseline at its text, so the control's box
    /// straddles the line's baseline. The engine's control has no inline baseline of its own:
    /// it sits on the line's baseline, which leaves the space below that baseline outside the
    /// line, and the text beside the control rides lower than it does in Chrome.
    ///
    /// A bottom margin of this distance takes the space back: the control's box then reaches
    /// below the baseline as it does in Chrome, and the line's baseline is where Chrome's is.
    #[must_use]
    pub fn field_baseline_offset(&self, node: NodeId) -> Option<f32> {
        let n = self.doc.get_node(blitz_id(node))?;
        let styles = n.primary_styles()?;
        let font = styles.get_font();
        let metrics = super::fonts::line_metrics(&mut self.font_ctx.borrow_mut(), font)?;
        let padding =
            super::computed::length::px(self.computed_style(node, "padding-bottom").ok()?.trim())?;
        let border = super::computed::length::px(
            self.computed_style(node, "border-bottom-width")
                .ok()?
                .trim(),
        )?;
        // The content box's height, and the part of it below the first line's baseline: the
        // text's own descent, half the leading, and the lines below the first one.
        let content = n.final_layout().content_box_height();
        let below = content - metrics.ascent - metrics.leading / 2.0;
        let offset = padding + border + below;
        offset.is_finite().then_some(offset.max(0.0))
    }

    /// The number of characters a text control holds: the `size` attribute of an input, the
    /// `cols` attribute of a textarea, and twenty when the attribute says nothing, or says
    /// something that is not a number.
    ///
    /// Chrome counts these characters in the width it gives a control that has no width of
    /// its own, so the count is the control's own.
    fn field_characters(&self, node: NodeId) -> Option<usize> {
        let tag = self.tag_name(node).ok()?;
        let name = if tag.eq_ignore_ascii_case("textarea") {
            "cols"
        } else {
            "size"
        };
        let Some(text) = self.attribute(node, name).ok().flatten() else {
            return Some(DEFAULT_CHARACTERS);
        };
        Some(parse_characters(&text))
    }

    /// The width Chrome gives a text control that has no width of its own: the number of
    /// characters it holds, each as wide as a character of its font.
    ///
    /// Chrome counts the characters of the `size` attribute of an input, or the `cols`
    /// attribute of a textarea, and gives the control that many characters of its font. The
    /// engine's control had a fixed width instead, so a page laid out around it was laid out
    /// around the wrong width, and everything after it on the line sat in the wrong place.
    #[must_use]
    pub fn field_default_width(&self, node: NodeId) -> Option<f32> {
        let n = self.doc.get_node(blitz_id(node))?;
        let styles = n.primary_styles()?;
        let font = styles.get_font();
        let widths = super::fonts::char_widths(&mut self.font_ctx.borrow_mut(), font)?;
        #[expect(
            clippy::cast_precision_loss,
            reason = "the count of characters is small beside the width of a line"
        )]
        let characters = self.field_characters(node)? as f32;
        let textarea = self
            .tag_name(node)
            .is_ok_and(|tag| tag.eq_ignore_ascii_case("textarea"));
        // Chrome's width is the average character width times the number of characters,
        // rounded up to a whole pixel.
        let mut width = widths.average * characters;
        if textarea {
            // A textarea holds a scrollbar, and Chrome keeps room for it beside the text.
            width += SCROLLBAR_WIDTH;
        } else if widths.widest > widths.average {
            // An input is as wide as the widest character it holds as well: Chrome adds the
            // difference between that character and the average one.
            width += widths.widest - widths.average;
        }
        let width = width.ceil();
        width.is_finite().then_some(width.max(0.0))
    }

    /// The width a text field's `width` must be for its box to fit its text, for
    /// `field-sizing: content`: the widest line of text, plus padding and border under
    /// `box-sizing: border-box`. `None` before the field is laid out, or when it has no text.
    ///
    /// A field with no text keeps the width it has: Chrome sizes a `field-sizing: content`
    /// field to its content, and an empty field has no content to size to.
    #[must_use]
    pub fn field_content_width(&self, node: NodeId) -> Option<f32> {
        let n = self.doc.get_node(blitz_id(node))?;
        let editor = &n.element_data()?.text_input_data()?.editor;
        if editor.raw_text().is_empty() {
            return None;
        }
        let layout = editor.try_layout()?;
        let scale = editor.get_scale().max(f32::MIN_POSITIVE);
        let text = layout
            .lines()
            .map(|line| line.metrics().advance)
            .fold(0.0_f32, f32::max)
            / scale;
        let border_box = self
            .doc
            .resolved_style_value(blitz_id(node), "box-sizing")
            .trim()
            == "border-box";
        let l = n.final_layout();
        let frame = l.padding.left + l.padding.right + l.border.left + l.border.right;
        let width = if border_box { text + frame } else { text };
        width.is_finite().then_some(width.max(0.0))
    }

    /// The height a text field's `height` must be for its box to fit its text, for
    /// `field-sizing: content`: the text's height, plus padding and border under
    /// `box-sizing: border-box`. `None` before the field is laid out.
    #[must_use]
    pub fn field_content_height(&self, node: NodeId) -> Option<f32> {
        let n = self.doc.get_node(blitz_id(node))?;
        let editor = &n.element_data()?.text_input_data()?.editor;
        let layout = editor.try_layout()?;
        let scale = editor.get_scale().max(f32::MIN_POSITIVE);
        let text = layout.height() / scale;
        let border_box = self
            .doc
            .resolved_style_value(blitz_id(node), "box-sizing")
            .trim()
            == "border-box";
        let l = n.final_layout();
        let frame = l.padding.top + l.padding.bottom + l.border.top + l.border.bottom;
        let height = if border_box { text + frame } else { text };
        height.is_finite().then_some(height.max(0.0))
    }
}
