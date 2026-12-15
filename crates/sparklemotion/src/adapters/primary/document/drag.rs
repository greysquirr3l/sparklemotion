//! HTML drag and drop on GPUI's drag and drop.
//!
//! A press on a `draggable=true` element (or inside one) arms a drag; GPUI starts it when the
//! pointer moves, with a preview entity that shows the element's text. A drop on a document,
//! from the same or another document, or files from the system as `ExternalPaths`, reaches the
//! drop handlers of the element under the pointer. A drag that starts anywhere else is not an
//! HTML drag: it is cancelled at once, so text selection keeps working.

use gpui::{
    AppContext as _, Context, Entity, ExternalPaths, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Window, div, px, rgb,
};

use crate::domain::ids::NodeId;

use super::model::DocumentModel;

/// The value GPUI carries for a drag that started in a document: the document it came from.
#[derive(Debug, Clone)]
pub struct DraggedElement {
    /// The model of the document the drag started in.
    pub(super) source: Entity<DocumentModel>,
}

/// The longest preview label, in characters.
const LABEL: usize = 40;

/// What follows the pointer during a drag.
#[derive(Debug)]
pub struct DragPreview {
    label: SharedString,
}

impl DragPreview {
    fn new(text: &str) -> Self {
        let trimmed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let label: String = trimmed.chars().take(LABEL).collect();
        Self {
            label: label.into(),
        }
    }
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div()
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(4.0))
            .bg(rgb(0x00ff_ffff))
            .border_1()
            .border_color(rgb(0x0099_99aa))
            .opacity(0.9)
            .child(self.label.clone())
    }
}

/// Makes the preview for a drag GPUI is starting, and marks the drag for cancelling when no
/// draggable element was pressed.
pub(super) fn preview(source: &DraggedElement, cx: &mut gpui::App) -> Entity<DragPreview> {
    let text = source.source.update(cx, |model, _| model.begin_drag());
    cx.new(|_| DragPreview::new(text.as_deref().unwrap_or("")))
}

/// Paths of files dropped from the system.
pub(super) fn paths(paths: &ExternalPaths) -> Vec<std::path::PathBuf> {
    paths.paths().to_vec()
}

/// The node being dragged, read from the document the drag came from.
pub(super) fn dragged(source: &DraggedElement, cx: &gpui::App) -> Option<NodeId> {
    source.source.read(cx).dragging()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_label_is_short_single_line_text() {
        let preview = DragPreview::new("  Hello\n   world  ");
        assert_eq!(preview.label.as_ref(), "Hello world");
        let long = DragPreview::new(&"x".repeat(100));
        assert_eq!(long.label.len(), LABEL);
    }
}
