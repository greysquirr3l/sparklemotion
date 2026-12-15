//! Keyboard actions on a document and their default key bindings.
//!
//! Editing and navigation keys go through GPUI actions, so an app can rebind them like any other
//! GPUI keybinding. Document keys are bound in the `HtmlDocument` key context; while a text
//! field has focus the context also holds `HtmlTextField`, whose editing keys take over the
//! keys the document would otherwise use to scroll or activate.

use gpui::{App, Global, KeyBinding};

pub use defined::*;

/// The actions, in a module of their own so the lint exception for GPUI's macro stays here.
mod defined {
    #![expect(
        clippy::derive_partial_eq_without_eq,
        reason = "GPUI's actions! macro derives PartialEq only"
    )]

    use gpui::actions;

    actions!(
        sparklemotion_document,
        [
            /// Moves focus to the next tab stop, leaving the document after its last one.
            FocusNext,
            /// Moves focus to the previous tab stop, leaving the document before its first one.
            FocusPrevious,
            /// Activates the focused element: clicks it, and submits its form for a submit button.
            Activate,
            /// Scrolls up by a line.
            ScrollLineUp,
            /// Scrolls down by a line.
            ScrollLineDown,
            /// Scrolls up by a page.
            ScrollPageUp,
            /// Scrolls down by a page.
            ScrollPageDown,
            /// Scrolls to the top.
            ScrollToTop,
            /// Scrolls to the bottom.
            ScrollToBottom,
            /// Copies the selected text to the clipboard.
            Copy,
        ]
    );

    actions!(
        sparklemotion_text_field,
        [
            /// Deletes the selection or the character before the caret.
            Backspace,
            /// Deletes the selection or the character after the caret.
            Delete,
            /// Deletes the word before the caret.
            DeleteWordLeft,
            /// Deletes the word after the caret.
            DeleteWordRight,
            /// Moves the caret left.
            Left,
            /// Moves the caret right.
            Right,
            /// Moves the caret up a line.
            Up,
            /// Moves the caret down a line.
            Down,
            /// Moves the caret a word left.
            WordLeft,
            /// Moves the caret a word right.
            WordRight,
            /// Moves the caret to the start of the line.
            LineStart,
            /// Moves the caret to the end of the line.
            LineEnd,
            /// Moves the caret to the start of the text.
            TextStart,
            /// Moves the caret to the end of the text.
            TextEnd,
            /// Extends the selection left.
            SelectLeft,
            /// Extends the selection right.
            SelectRight,
            /// Extends the selection up a line.
            SelectUp,
            /// Extends the selection down a line.
            SelectDown,
            /// Extends the selection a word left.
            SelectWordLeft,
            /// Extends the selection a word right.
            SelectWordRight,
            /// Extends the selection to the start of the line.
            SelectLineStart,
            /// Extends the selection to the end of the line.
            SelectLineEnd,
            /// Selects the whole value.
            SelectAll,
            /// Copies the selection.
            CopyText,
            /// Cuts the selection.
            Cut,
            /// Pastes the clipboard's text.
            Paste,
            /// Enter: a new line in a text area, the form's submission in a field.
            Newline,
            /// Escape: closes the newest popover or modal dialog.
            Dismiss,
        ]
    );

    actions!(
        sparklemotion_menu,
        [
            /// Moves to the next option of the open menu.
            MenuNext,
            /// Moves to the previous option of the open menu.
            MenuPrevious,
            /// Chooses the option moved to.
            MenuChoose,
            /// Closes the menu without choosing.
            MenuClose,
        ]
    );
}

/// The key context documents are rendered in.
pub const KEY_CONTEXT: &str = "HtmlDocument";

/// Added to the key context while a text field has focus.
pub const FIELD_CONTEXT: &str = "HtmlTextField";

/// Added to the key context while a `<select>` menu or an input's suggestions are open.
pub const MENU_CONTEXT: &str = "HtmlMenu";

/// Document keys that a text field uses for itself.
const NOT_IN_FIELD: &str = "HtmlDocument && !HtmlTextField";

/// A key with the platform's command modifier: `cmd` on macOS, `ctrl` elsewhere.
macro_rules! cmd {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

/// A key with the word-move modifier: `alt` on macOS, `ctrl` elsewhere.
macro_rules! word {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("alt-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

struct Bound;

impl Global for Bound {}

/// Binds the default keys for documents, once per app.
///
/// Tab and Shift-Tab move focus, Enter and Space activate, and the arrow, page and Home/End keys
/// scroll; in a text field the platform's editing shortcuts edit, and Up and Down step a number
/// field. While a menu is open, Up and Down move through it, Enter chooses and Escape closes it.
/// [`HtmlDocument`] calls it when the first document is made; an app that wants other keys binds
/// the actions itself.
///
/// [`HtmlDocument`]: super::HtmlDocument
pub fn bind_keys(cx: &mut App) {
    if cx.has_global::<Bound>() {
        return;
    }
    cx.set_global(Bound);
    let doc = Some(KEY_CONTEXT);
    let page = Some(NOT_IN_FIELD);
    cx.bind_keys([
        KeyBinding::new("tab", FocusNext, doc),
        KeyBinding::new("shift-tab", FocusPrevious, doc),
        KeyBinding::new("enter", Activate, page),
        KeyBinding::new("space", Activate, page),
        KeyBinding::new("up", ScrollLineUp, page),
        KeyBinding::new("down", ScrollLineDown, page),
        KeyBinding::new("pageup", ScrollPageUp, doc),
        KeyBinding::new("pagedown", ScrollPageDown, doc),
        KeyBinding::new("home", ScrollToTop, page),
        KeyBinding::new("end", ScrollToBottom, page),
        KeyBinding::new(cmd!("c"), Copy, page),
        KeyBinding::new("escape", Dismiss, doc),
    ]);
    let field = Some(FIELD_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, field),
        KeyBinding::new("shift-backspace", Backspace, field),
        KeyBinding::new("delete", Delete, field),
        KeyBinding::new(word!("backspace"), DeleteWordLeft, field),
        KeyBinding::new(word!("delete"), DeleteWordRight, field),
        KeyBinding::new("left", Left, field),
        KeyBinding::new("right", Right, field),
        KeyBinding::new("up", Up, field),
        KeyBinding::new("down", Down, field),
        KeyBinding::new(word!("left"), WordLeft, field),
        KeyBinding::new(word!("right"), WordRight, field),
        KeyBinding::new("home", LineStart, field),
        KeyBinding::new("end", LineEnd, field),
        KeyBinding::new(cmd!("left"), LineStart, field),
        KeyBinding::new(cmd!("right"), LineEnd, field),
        KeyBinding::new(cmd!("up"), TextStart, field),
        KeyBinding::new(cmd!("down"), TextEnd, field),
        KeyBinding::new("shift-left", SelectLeft, field),
        KeyBinding::new("shift-right", SelectRight, field),
        KeyBinding::new("shift-up", SelectUp, field),
        KeyBinding::new("shift-down", SelectDown, field),
        KeyBinding::new(word!("shift-left"), SelectWordLeft, field),
        KeyBinding::new(word!("shift-right"), SelectWordRight, field),
        KeyBinding::new("shift-home", SelectLineStart, field),
        KeyBinding::new("shift-end", SelectLineEnd, field),
        KeyBinding::new(cmd!("a"), SelectAll, field),
        KeyBinding::new(cmd!("c"), CopyText, field),
        KeyBinding::new(cmd!("x"), Cut, field),
        KeyBinding::new(cmd!("v"), Paste, field),
        KeyBinding::new("enter", Newline, field),
    ]);
    // Bound last: at the same context depth GPUI prefers the later binding, so while a menu is
    // open these keys work it instead of moving the caret, scrolling or activating.
    let menu = Some(MENU_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("down", MenuNext, menu),
        KeyBinding::new("up", MenuPrevious, menu),
        KeyBinding::new("enter", MenuChoose, menu),
        KeyBinding::new("escape", MenuClose, menu),
    ]);
}
