//! Scroll state and scrolling an element into view.

use gpui::Context;

use crate::adapters::secondary::engine::computed::length::{Bases, DEFAULT_FONT_SIZE, px};
use crate::adapters::secondary::engine::computed::scroll_padding;
use crate::domain::geometry::{Point, Px, Rect, Size};
use crate::domain::ids::NodeId;
use crate::domain::scroll::{ScrollState, scroll_state};
use crate::domain::spatial::SpatialKind;

use super::DocumentModel;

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

    /// The document's `scroll-padding-top`. The engine does not keep `scroll-padding`, so the
    /// CSS shim moves it to a custom property, and the engine reads the padding from those.
    fn scroll_padding_top(&self, root: NodeId) -> f32 {
        // The document scrolls in the viewport, which is its scrollport.
        let viewport = self
            .viewport()
            .map_or_else(Size::default, |viewport| viewport.size);
        let font_size = self.font_size(root);
        let bases = Bases {
            scrollport: viewport,
            viewport,
            font_size,
            root_font_size: font_size,
        };
        scroll_padding(
            |name| self.engine.computed_style(root, name).unwrap_or_default(),
            &bases,
        )
        .top
    }

    /// The font size an element has, in pixels.
    fn font_size(&self, node: NodeId) -> f32 {
        px(&self
            .engine
            .computed_style(node, "font-size")
            .unwrap_or_default())
        .unwrap_or(DEFAULT_FONT_SIZE)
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
