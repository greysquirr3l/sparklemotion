//! The pointer over a document: what it hovers, what it presses, and the cursor.

use gpui::{Context, CursorStyle};

use crate::adapters::secondary::engine::{EngineDocument, EngineError};
use crate::application::set_environment::move_pointer_state;
use crate::domain::element_state::ElementState;
use crate::domain::geometry::Point;
use crate::domain::ids::NodeId;

use super::super::DocumentEvent;
use super::super::cursor;
use super::super::events::{DomEvent, DomEventKind, Handler, chain, link_around};
use super::DocumentModel;

/// The pointer's state.
#[derive(Debug)]
pub(in crate::adapters::primary::document) struct Pointer {
    /// Where the pointer was last, in document CSS pixels.
    pub(in crate::adapters::primary::document) at: Point,
    /// The hovered element and its ancestors, innermost first.
    hovered: Vec<NodeId>,
    /// The pressed element and its ancestors, while the primary button is down.
    pressed: Vec<NodeId>,
    /// The range slider the primary button is dragging.
    pub(in crate::adapters::primary::document) sliding: Option<NodeId>,
    /// A press focused the document, so gaining window focus must not move it again.
    pub(in crate::adapters::primary::document) clicked: bool,
    /// The cursor the hovered element asks for.
    pub(in crate::adapters::primary::document) cursor: CursorStyle,
}

impl Default for Pointer {
    fn default() -> Self {
        Self {
            at: Point::default(),
            hovered: Vec::new(),
            pressed: Vec::new(),
            cursor: CursorStyle::Arrow,
            clicked: false,
            sliding: None,
        }
    }
}

/// Elements that submit the form around them when clicked.
const SUBMITTER: &str =
    "button:not([type]), button[type=submit], input[type=submit], input[type=image]";

impl DocumentModel {
    /// The element under `point`, or `None` when the layout is stale or nothing is there.
    pub(super) fn hit(&self, point: Point) -> Option<NodeId> {
        self.engine.node_at_point(point).ok().flatten()
    }

    pub(super) fn report<E: std::fmt::Display>(result: Result<(), E>, cx: &mut Context<'_, Self>) {
        if let Err(error) = result {
            cx.emit(DocumentEvent::Failed(error.to_string()));
        }
    }

    /// Moves `state` from one chain to another and marks the frame stale when anything changed.
    fn move_state(
        &mut self,
        state: ElementState,
        from: &[NodeId],
        to: &[NodeId],
        cx: &mut Context<'_, Self>,
    ) {
        if from == to {
            return;
        }
        let result = self.edit(cx, |engine| move_pointer_state(engine, state, from, to));
        Self::report(result, cx);
    }

    /// The pointer moved to `point` (document CSS pixels) over the document.
    pub(in crate::adapters::primary::document) fn pointer_move(
        &mut self,
        point: Point,
        cx: &mut Context<'_, Self>,
    ) {
        self.pointer.at = point;
        let Some(hit) = self.hit(point) else { return };
        if self.pointer.hovered.first() == Some(&hit) {
            return;
        }
        let to = chain(&self.engine, hit);
        let from = std::mem::take(&mut self.pointer.hovered);
        self.move_state(ElementState::Hover, &from, &to, cx);
        self.pointer.cursor = self
            .engine
            .computed_style(hit, "cursor")
            .map_or(CursorStyle::Arrow, |c| cursor::from_css(&c));
        self.pointer.hovered = to;
    }

    /// The pointer left the document.
    pub(in crate::adapters::primary::document) fn pointer_leave(
        &mut self,
        cx: &mut Context<'_, Self>,
    ) {
        let from = std::mem::take(&mut self.pointer.hovered);
        self.move_state(ElementState::Hover, &from, &[], cx);
        self.pointer.cursor = CursorStyle::Arrow;
    }

    /// The primary button went down at `point`.
    pub(in crate::adapters::primary::document) fn pointer_down(
        &mut self,
        point: Point,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(hit) = self.hit(point) else { return };
        let to = chain(&self.engine, hit);
        let from = std::mem::take(&mut self.pointer.pressed);
        self.move_state(ElementState::Active, &from, &to, cx);
        self.pointer.pressed = to;
        self.pointer.clicked = true;
        self.focus_from_click(hit, cx);
        self.field_press(hit, point, cx);
        self.pointer.sliding = self.slide(hit, point, cx).then_some(hit);
        self.arm_drag(hit);
        if self.drag_armed() {
            // A press on a draggable element starts a drag, not a selection.
            return;
        }
        self.select_from(point, cx);
    }

    /// True once after a press focused the document.
    pub(in crate::adapters::primary::document) const fn take_click_focus(&mut self) -> bool {
        let clicked = self.pointer.clicked;
        self.pointer.clicked = false;
        clicked
    }

    /// The primary button went up at `point`. Returns the handlers to call for the click (and
    /// the submit it causes), or nothing when the press started elsewhere.
    pub(in crate::adapters::primary::document) fn pointer_up(
        &mut self,
        point: Point,
        cx: &mut Context<'_, Self>,
    ) -> Vec<(Handler, DomEvent)> {
        self.field_release();
        self.pointer.sliding = None;
        let pressed = std::mem::take(&mut self.pointer.pressed);
        self.move_state(ElementState::Active, &pressed, &[], cx);
        let Some(hit) = self.hit(point) else {
            // A click on nothing is a click outside every popover.
            self.press_popovers(None, cx);
            return Vec::new();
        };
        // The click goes to the innermost element that holds both the press and the release.
        let Some(target) = chain(&self.engine, hit)
            .into_iter()
            .find(|n| pressed.contains(n))
        else {
            return Vec::new();
        };
        let mut out =
            self.handlers
                .deliveries(&self.engine, &DomEventKind::Click, target, Some(point));
        if let Some(href) = link_around(&self.engine, target) {
            out.extend(self.handlers.deliveries(
                &self.engine,
                &DomEventKind::Navigate { href },
                target,
                Some(point),
            ));
        }
        if let Some((button, form)) = self.submitted_form(target) {
            out.extend(self.submit(form, Some(button)));
        }
        self.press_popovers(Some(target), cx);
        out.extend(self.toggle_control(target, cx));
        self.open_menu(target, cx);
        if self.engine.is_text_field(target) {
            self.suggest(target, cx);
        }
        out
    }

    /// The form a click on `target` submits: the nearest form around the nearest submit button
    /// that holds the target.
    pub(super) fn submitted_form(&self, target: NodeId) -> Option<(NodeId, NodeId)> {
        let ancestors = chain(&self.engine, target);
        let button = *ancestors
            .iter()
            .find(|n| self.engine.matches(**n, SUBMITTER).unwrap_or(false))?;
        Some((button, self.form_of(button)?))
    }
}

impl DocumentModel {
    /// A click at `target`: a `popovertarget` button opens or closes its popover, and a click
    /// outside the open auto popovers closes them. The document is edited only when a popover
    /// is involved.
    fn press_popovers(&mut self, target: Option<NodeId>, cx: &mut Context<'_, Self>) {
        let involved = !self.engine.top_layer().is_empty()
            || target.is_some_and(|t| self.engine.popover_invoker(t).is_some());
        if involved {
            let result = self.edit(cx, |engine| engine.press_for_popovers(target).map(|_| ()));
            Self::report(result, cx);
        }
    }

    /// Escape: closes the newest auto popover or modal dialog. Returns false when there was
    /// none, for the key to go on to the next handler.
    pub(in crate::adapters::primary::document) fn dismiss_top(
        &mut self,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        if self.engine.top_layer().is_empty() {
            return false;
        }
        let result = self.edit(cx, EngineDocument::dismiss_top);
        match result {
            Ok(closed) => closed,
            Err(error) => {
                Self::report::<EngineError>(Err(error), cx);
                false
            }
        }
    }
}
