//! The top layer in the view: popovers and modal dialogs opened from Rust or by the user, and
//! their painting above everything else in the window.
//!
//! The engine paints top-layer elements last (`engine/top_layer.rs`). The view splits the frame
//! there: the document element paints its content clipped to its box, and the top layer goes
//! to GPUI's deferred drawing (priority 1), so it paints above native elements drawn after the
//! document and can overflow the document's box, with a hitbox that occludes what is under it.
//! Clicks and the wheel over that hitbox still reach the document.
//!
//! Limits: a native view mounted in a slot inside a top-layer element is not painted there, and
//! a modal dialog does not make the rest of the document inert.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, Bounds, Context, Element, ElementId, Entity, GlobalElementId, Hitbox, HitboxBehavior,
    InspectorElementId, LayoutId, Pixels, Point, Style, Window, point, px, size,
};

use crate::adapters::primary::paint::{FramePart, Painter};
use crate::adapters::secondary::engine::EngineError;
use crate::application::present_frame::Frame;
use crate::domain::ids::NodeId;
use crate::domain::region;

use super::HtmlDocument;
use super::keys::Dismiss;
use super::model::DocumentModel;

impl HtmlDocument {
    /// Opens a popover, as `showPopover()` does.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::WrongElement`] for an element without a `popover` attribute.
    pub fn show_popover(&mut self, node: NodeId, cx: &mut App) -> Result<(), EngineError> {
        self.handle()
            .update(cx, |doc| doc.show_popover(node, None).map(|_| ()))
    }

    /// Closes a popover, as `hidePopover()` does.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`] for a node that is gone.
    pub fn hide_popover(&mut self, node: NodeId, cx: &mut App) -> Result<(), EngineError> {
        self.handle()
            .update(cx, |doc| doc.hide_popover(node).map(|_| ()))
    }

    /// Opens a `<dialog>` as a modal, as `showModal()` does: above everything, with its
    /// `::backdrop`, closed by Escape.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::WrongElement`] for an element that is not a `<dialog>`.
    pub fn show_modal(&mut self, dialog: NodeId, cx: &mut App) -> Result<(), EngineError> {
        self.handle().update(cx, |doc| doc.show_modal(dialog))
    }

    /// Closes a `<dialog>`, as `close()` does.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`] for a node that is gone.
    pub fn close_dialog(&mut self, dialog: NodeId, cx: &mut App) -> Result<(), EngineError> {
        self.handle().update(cx, |doc| doc.close_dialog(dialog))
    }

    /// Escape: closes the newest popover or modal dialog, or lets the key go on.
    pub(super) fn on_dismiss(&mut self, _: &Dismiss, _: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.model.update(cx, DocumentModel::dismiss_top) {
            cx.propagate();
        }
    }
}

/// Where the frame's top layer starts: the first item from which every item belongs to a
/// top-layer element. `None` when the top layer is empty.
pub(super) fn split(frame: &Frame, nodes: &std::collections::HashSet<NodeId>) -> Option<usize> {
    if nodes.is_empty() {
        return None;
    }
    let items = frame.flat.items();
    let kept = items
        .iter()
        .rev()
        .take_while(|item| nodes.contains(&item.node()))
        .count();
    (kept > 0).then(|| items.len() - kept)
}

/// The top layer of one frame, drawn by GPUI after everything else.
pub(super) struct TopLayerElement {
    pub(super) frame: Arc<Frame>,
    pub(super) start: usize,
    pub(super) origin: Point<Pixels>,
    pub(super) painter: Rc<RefCell<Painter>>,
    pub(super) model: Entity<DocumentModel>,
    /// Where the document's handlers find the hitbox, set in prepaint.
    pub(super) hitbox: Rc<RefCell<Option<Hitbox>>>,
}

impl Element for TopLayerElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (window.request_layout(Style::default(), [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        // The area the top layer paints, which occludes what lies under it.
        let area = self
            .frame
            .flat
            .items()
            .get(self.start..)
            .unwrap_or_default()
            .iter()
            .filter_map(region::item_area)
            .reduce(region::union);
        let hitbox = area.map(|rect| {
            let bounds = Bounds {
                origin: point(
                    self.origin.x + px(rect.origin.x.0),
                    self.origin.y + px(rect.origin.y.0),
                ),
                size: size(px(rect.size.width.0), px(rect.size.height.0)),
            };
            window.insert_hitbox(bounds, HitboxBehavior::BlockMouse)
        });
        *self.hitbox.borrow_mut() = hitbox;
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(hitbox) = self.hitbox.borrow().as_ref() {
            window.set_cursor_style(self.model.read(cx).cursor(), hitbox);
        }
        if let Ok(mut painter) = self.painter.try_borrow_mut() {
            painter.paint_part(
                window,
                self.origin,
                &self.frame.flat,
                &self.frame.resources,
                self.start..usize::MAX,
                FramePart::End,
                &mut |_, _| {},
            );
        }
    }
}
