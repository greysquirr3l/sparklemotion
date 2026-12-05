//! Keyboard actions on a document and their default key bindings.
//!
//! Editing and navigation keys go through GPUI actions bound in the `HtmlDocument` key context,
//! so an app can rebind them like any other GPUI keybinding.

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
        ohmy_document,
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
}

/// The copy shortcut of the platform.
const COPY: &str = if cfg!(target_os = "macos") {
    "cmd-c"
} else {
    "ctrl-c"
};

/// The key context documents are rendered in.
pub const KEY_CONTEXT: &str = "HtmlDocument";

struct Bound;

impl Global for Bound {}

/// Binds the default keys for documents, once per app.
///
/// Tab and Shift-Tab move focus, Enter and Space activate, the arrow, page and Home/End keys scroll. [`HtmlDocument`] calls it when the
/// first document is made; an app that wants other keys binds the actions itself.
///
/// [`HtmlDocument`]: super::HtmlDocument
pub fn bind_keys(cx: &mut App) {
    if cx.has_global::<Bound>() {
        return;
    }
    cx.set_global(Bound);
    let context = Some(KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("tab", FocusNext, context),
        KeyBinding::new("shift-tab", FocusPrevious, context),
        KeyBinding::new("enter", Activate, context),
        KeyBinding::new("space", Activate, context),
        KeyBinding::new("up", ScrollLineUp, context),
        KeyBinding::new("down", ScrollLineDown, context),
        KeyBinding::new("pageup", ScrollPageUp, context),
        KeyBinding::new("pagedown", ScrollPageDown, context),
        KeyBinding::new("home", ScrollToTop, context),
        KeyBinding::new("end", ScrollToBottom, context),
        KeyBinding::new(COPY, Copy, context),
    ]);
}
