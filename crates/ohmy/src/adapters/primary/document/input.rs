//! Pointer and wheel input on a document: what the element registers in paint.

use gpui::{
    DispatchPhase, Entity, FocusHandle, Hitbox, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, ScrollEvent, Window, px,
};

use crate::domain::geometry::{Point, Px};

use super::events;
use super::model::DocumentModel;

/// How far one wheel line scrolls, in CSS pixels.
const LINE: f32 = 20.0;

/// A point in the window as document CSS pixels, for a document painted at `origin`.
pub(super) fn to_document(position: gpui::Point<Pixels>, origin: gpui::Point<Pixels>) -> Point {
    Point::new(
        Px(f32::from(position.x - origin.x)),
        Px(f32::from(position.y - origin.y)),
    )
}

/// Scrolls the document under the pointer. A wheel delta points the way the content moves, so
/// the scroll offset moves the other way. The event stops here when something scrolled, and
/// goes on to the views around the document when nothing could.
pub(super) fn on_scroll(
    window: &mut Window,
    model: Entity<DocumentModel>,
    hitbox: Hitbox,
    origin: gpui::Point<Pixels>,
) {
    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || !hitbox.should_handle_scroll(window) {
            return;
        }
        let delta = event.delta.pixel_delta(px(LINE));
        let by = Point::new(Px(-f32::from(delta.x)), Px(-f32::from(delta.y)));
        let at = to_document(event.position, origin);
        if model.update(cx, |model, cx| model.scroll(at, by, cx)) {
            cx.stop_propagation();
        }
    });
}

/// Hover, press and click. Hover follows the pointer while it is over the document's hitbox
/// and clears when it leaves; a click is a primary press and release on the document.
pub(super) fn on_pointer(
    window: &mut Window,
    model: &Entity<DocumentModel>,
    hitbox: &Hitbox,
    focus: &FocusHandle,
    origin: gpui::Point<Pixels>,
) {
    let (moved, area) = (model.clone(), hitbox.clone());
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        if cx.has_active_drag() {
            if moved.update(cx, |model, _| model.take_cancel()) {
                // GPUI started a drag that no draggable element asked for.
                cx.stop_active_drag(window);
            } else if area.bounds.contains(&event.position) {
                let at = to_document(event.position, origin);
                let deliveries = moved.update(cx, |model, _| model.drag_over(at));
                events::deliver(deliveries, window, cx);
                return;
            }
        }
        if event.pressed_button == Some(MouseButton::Left) {
            // A drag that started in the document keeps selecting outside it.
            let at = to_document(event.position, origin);
            moved.update(cx, |model, cx| model.select_to(at, cx));
        }
        if area.is_hovered(window) {
            let at = to_document(event.position, origin);
            moved.update(cx, |model, cx| model.pointer_move(at, cx));
        } else {
            moved.update(cx, DocumentModel::pointer_leave);
        }
    });
    let (pressed, area, focus) = (model.clone(), hitbox.clone(), focus.clone());
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble
            || event.button != MouseButton::Left
            || !area.is_hovered(window)
        {
            return;
        }
        let at = to_document(event.position, origin);
        pressed.update(cx, |model, cx| model.pointer_down(at, cx));
        window.focus(&focus, cx);
    });
    let released = model.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
            return;
        }
        let at = to_document(event.position, origin);
        let deliveries = released.update(cx, |model, cx| model.pointer_up(at, cx));
        events::deliver(deliveries, window, cx);
    });
}
