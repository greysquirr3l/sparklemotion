//! What the document does when something is dropped on it.

use gpui::{App, Context, ExternalPaths, Window};

use super::HtmlDocument;
use super::drag::{self, DraggedElement};
use super::events::{self, DomEventKind};
use super::input::to_document;

impl HtmlDocument {
    /// An element dragged from this or another document was dropped here.
    pub(super) fn on_element_drop(
        &mut self,
        dragged: &DraggedElement,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let node = drag::dragged(dragged, cx);
        let kind = DomEventKind::Drop {
            paths: Vec::new(),
            dragged: node,
        };
        self.deliver_drop(&kind, window, cx);
        dragged.source.update(cx, |model, _| model.end_drag());
    }

    /// Files were dropped here from the system.
    pub(super) fn on_files_drop(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let kind = DomEventKind::Drop {
            paths: drag::paths(paths),
            dragged: None,
        };
        self.deliver_drop(&kind, window, cx);
    }

    fn deliver_drop(&self, kind: &DomEventKind, window: &mut Window, cx: &mut Context<'_, Self>) {
        let origin = self.model.read(cx).origin();
        let at = to_document(window.mouse_position(), origin);
        let deliveries = self
            .model
            .update(cx, |model, cx| model.drop_at(at, kind, cx));
        events::deliver(deliveries, window, cx);
    }
}

/// The preview of a drag starting in the document; its `dragstart` handlers run here.
pub(super) fn start(
    dragged: &DraggedElement,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Entity<drag::DragPreview> {
    let preview = drag::preview(dragged, cx);
    let deliveries = dragged.source.read(cx).drag_started();
    events::deliver(deliveries, window, cx);
    preview
}
