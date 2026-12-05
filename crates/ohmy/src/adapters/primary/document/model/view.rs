//! Scroll state and scrolling an element into view.

use gpui::Context;

use crate::domain::geometry::{Point, Px, Rect};
use crate::domain::ids::NodeId;
use crate::domain::scroll::{ScrollState, scroll_state};
use crate::domain::spatial::SpatialKind;

use super::DocumentModel;

/// A computed length such as `12px`, in CSS pixels; anything else is 0.
fn px(value: &str) -> f32 {
    value
        .trim()
        .strip_suffix("px")
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(0.0)
}

impl DocumentModel {
    /// The viewport of the last frame, in CSS pixels.
    pub(super) fn viewport(&self) -> Option<Rect> {
        let frame = self.presenter.current()?;
        match frame.placed.spatial().first()?.kind {
            SpatialKind::Root { viewport } => Some(viewport),
            _ => None,
        }
    }

    /// The scroll state of the element's scroll container, or of the document for the root.
    pub(in crate::adapters::primary::document) fn scroll_state(
        &self,
        node: NodeId,
    ) -> Option<ScrollState> {
        let frame = self.presenter.current()?;
        scroll_state(frame.placed.spatial(), node)
    }

    /// The document's `scroll-padding-top`. The engine does not keep `scroll-padding`, so the CSS
    /// shim moves it to `--ohmy-scroll-padding-top` (or the shorthand's first value).
    fn scroll_padding_top(&self, root: NodeId) -> f32 {
        let read = |name: &str| {
            self.engine
                .computed_style(root, name)
                .ok()
                .and_then(|v| v.split_whitespace().next().map(px))
        };
        read("--ohmy-scroll-padding-top")
            .filter(|v| *v > 0.0)
            .or_else(|| read("--ohmy-scroll-padding"))
            .unwrap_or(0.0)
    }

    /// Scrolls the document so `node` is in view, keeping `scroll-padding-top` clear above it,
    /// as focus moves and anchors do. Nothing happens when it is in view already.
    pub(in crate::adapters::primary::document) fn scroll_into_view(
        &mut self,
        node: NodeId,
        cx: &mut Context<'_, Self>,
    ) {
        let (Some(root), Some(viewport)) = (self.engine.root(), self.viewport()) else {
            return;
        };
        let Ok(rect) = self.engine.rect_of(node) else {
            return;
        };
        let padding = self.scroll_padding_top(root);
        let top = rect.origin.y.0;
        let by = if top < padding {
            top - padding
        } else if rect.bottom().0 > viewport.size.height.0 {
            (rect.bottom().0 - viewport.size.height.0).min(top - padding)
        } else {
            return;
        };
        let Some(frame) = self
            .presenter
            .current()
            .and_then(|f| f.placed.scroll_frame(root))
        else {
            return;
        };
        if let Some((moved, owner)) = self
            .presenter
            .scroll_frame(frame, Point::new(Px(0.0), Px(by)))
        {
            self.scrolled(moved, owner, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::px;

    #[test]
    fn lengths_parse_from_computed_px() {
        assert!((px("12px") - 12.0).abs() < f32::EPSILON);
        assert!(px("auto").abs() < f32::EPSILON);
    }
}
