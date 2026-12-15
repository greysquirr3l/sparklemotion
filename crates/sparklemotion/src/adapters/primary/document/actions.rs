//! What the document does with its keyboard actions and with focus coming and going.

use gpui::{ClipboardItem, Context, Window};

use crate::domain::geometry::{Point, Px};
use crate::domain::spatial::SpatialKind;

use super::HtmlDocument;
use super::events;
use super::keys::{
    Activate, Copy, FocusNext, FocusPrevious, ScrollLineDown, ScrollLineUp, ScrollPageDown,
    ScrollPageUp, ScrollToBottom, ScrollToTop,
};

/// How far a line scroll goes, in CSS pixels.
const LINE: f32 = 40.0;

impl HtmlDocument {
    pub(super) fn on_focus_next(
        &mut self,
        _: &FocusNext,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.tab(false, window, cx);
    }

    pub(super) fn on_focus_previous(
        &mut self,
        _: &FocusPrevious,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.tab(true, window, cx);
    }

    /// Moves focus inside the document, or hands it to the window's next tab stop past the
    /// document's ends.
    fn tab(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        let stayed = self
            .model
            .update(cx, |model, cx| model.move_focus(backwards, cx));
        if !stayed {
            self.leaving = true;
            if backwards {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            self.leaving = false;
        }
    }

    pub(super) fn on_activate(
        &mut self,
        _: &Activate,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let deliveries = self.model.update(cx, |model, cx| model.activate(cx));
        if deliveries.is_empty() && self.model.read(cx).focused().is_none() {
            self.scroll_keys(Point::new(Px(0.0), Px(self.page(cx))), cx);
            return;
        }
        events::deliver(deliveries, window, cx);
    }

    /// The height of a page scroll: most of the viewport.
    fn page(&self, cx: &Context<'_, Self>) -> f32 {
        let viewport = self
            .model
            .read(cx)
            .current()
            .and_then(
                |frame| match frame.placed.spatial().first().map(|n| n.kind) {
                    Some(SpatialKind::Root { viewport }) => Some(viewport.size.height.0),
                    _ => None,
                },
            )
            .unwrap_or(LINE);
        (viewport * 0.875).max(LINE)
    }

    fn scroll_keys(&self, by: Point, cx: &mut Context<'_, Self>) {
        self.model.update(cx, |model, cx| {
            let at = model.pointer_at();
            model.scroll(at, by, cx)
        });
    }

    pub(super) fn on_line_up(
        &mut self,
        _: &ScrollLineUp,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.scroll_keys(Point::new(Px(0.0), Px(-LINE)), cx);
    }

    pub(super) fn on_line_down(
        &mut self,
        _: &ScrollLineDown,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.scroll_keys(Point::new(Px(0.0), Px(LINE)), cx);
    }

    pub(super) fn on_page_up(
        &mut self,
        _: &ScrollPageUp,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let page = self.page(cx);
        self.scroll_keys(Point::new(Px(0.0), Px(-page)), cx);
    }

    pub(super) fn on_page_down(
        &mut self,
        _: &ScrollPageDown,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let page = self.page(cx);
        self.scroll_keys(Point::new(Px(0.0), Px(page)), cx);
    }

    pub(super) fn on_top(&mut self, _: &ScrollToTop, _: &mut Window, cx: &mut Context<'_, Self>) {
        self.model
            .update(cx, |model, cx| model.scroll_to_edge(false, cx));
    }

    pub(super) fn on_bottom(
        &mut self,
        _: &ScrollToBottom,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.model
            .update(cx, |model, cx| model.scroll_to_edge(true, cx));
    }

    pub(super) fn on_copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(text) = self.model.read(cx).selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// The document's focus handle gained focus from outside: Tab from a native view starts at
    /// the first stop, Shift-Tab at the last. A click picks its own element and is left alone.
    pub(super) fn on_focus_in(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let clicked = self.model.update(cx, |model, _| model.take_click_focus());
        if self.leaving || clicked {
            return;
        }
        let has_focus = self.model.read(cx).focused().is_some();
        if !has_focus && window.last_input_was_keyboard() {
            // Shift-Tab from the view after the document enters at its last stop.
            let backwards = self.model.read(cx).shift();
            self.model
                .update(cx, |model, cx| model.move_focus(backwards, cx));
        }
    }

    /// The document lost focus: nothing in it matches `:focus` any more.
    pub(super) fn on_focus_lost(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) {
        self.model
            .update(cx, |model, cx| model.set_focus(None, false, cx));
    }
}
