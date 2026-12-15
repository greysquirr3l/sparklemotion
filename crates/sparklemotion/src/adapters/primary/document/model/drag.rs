//! The model's side of drag and drop: which element a press armed, and what was dragged.

use gpui::Context;

use crate::domain::geometry::Point;
use crate::domain::ids::NodeId;

use super::super::events::{DomEvent, DomEventKind, Handler, chain};
use super::DocumentModel;

/// Drag state.
#[derive(Debug, Default)]
pub(in crate::adapters::primary::document) struct Drag {
    /// The draggable element a press landed in.
    armed: Option<NodeId>,
    /// The element being dragged.
    dragging: Option<NodeId>,
    /// GPUI started a drag that is not an HTML drag; it is to be stopped.
    cancel: bool,
    /// The element the drag was last over, for `dragover` once per element.
    over: Option<NodeId>,
}

impl DocumentModel {
    /// True when the last press landed in a draggable element.
    pub(super) const fn drag_armed(&self) -> bool {
        self.drag.armed.is_some()
    }

    /// A press at `target`: arms a drag when it is in a `draggable=true` element.
    pub(super) fn arm_drag(&mut self, target: NodeId) {
        self.drag.armed = chain(&self.engine, target)
            .into_iter()
            .find(|n| self.engine.matches(*n, "[draggable=true]").unwrap_or(false));
        self.drag.dragging = None;
        self.drag.over = None;
    }

    /// GPUI starts a drag: the armed element is now dragged, and its text labels the preview.
    /// With nothing armed the drag is to be cancelled.
    pub(in crate::adapters::primary::document) fn begin_drag(&mut self) -> Option<String> {
        self.drag.dragging = self.drag.armed.take();
        self.drag.cancel = self.drag.dragging.is_none();
        let node = self.drag.dragging?;
        self.engine.text_content(node).ok()
    }

    /// The handlers for the `dragstart` of the element just dragged.
    pub(in crate::adapters::primary::document) fn drag_started(&self) -> Vec<(Handler, DomEvent)> {
        self.drag.dragging.map_or_else(Vec::new, |node| {
            self.handlers
                .deliveries(&self.engine, &DomEventKind::DragStart, node, None)
        })
    }

    /// True once after GPUI started a drag that no draggable element asked for.
    pub(in crate::adapters::primary::document) const fn take_cancel(&mut self) -> bool {
        let cancel = self.drag.cancel;
        self.drag.cancel = false;
        cancel
    }

    /// The element being dragged.
    pub(in crate::adapters::primary::document) const fn dragging(&self) -> Option<NodeId> {
        self.drag.dragging
    }

    /// A drag is over `point`: the `dragover` handlers of the element there, once per element.
    pub(in crate::adapters::primary::document) fn drag_over(
        &mut self,
        point: Point,
    ) -> Vec<(Handler, DomEvent)> {
        let Some(hit) = self.hit(point) else {
            return Vec::new();
        };
        if self.drag.over == Some(hit) {
            return Vec::new();
        }
        self.drag.over = Some(hit);
        self.handlers
            .deliveries(&self.engine, &DomEventKind::DragOver, hit, Some(point))
    }

    /// Something was dropped at `point`: the drop handlers of the element there.
    pub(in crate::adapters::primary::document) fn drop_at(
        &mut self,
        point: Point,
        kind: &DomEventKind,
        cx: &mut Context<'_, Self>,
    ) -> Vec<(Handler, DomEvent)> {
        self.drag.over = None;
        cx.notify();
        let Some(hit) = self.hit(point) else {
            return Vec::new();
        };
        self.handlers
            .deliveries(&self.engine, kind, hit, Some(point))
    }

    /// The drag is over.
    pub(in crate::adapters::primary::document) fn end_drag(&mut self) {
        self.drag = Drag::default();
    }
}
