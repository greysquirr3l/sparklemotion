//! Pointer and wheel input on a document: what the element registers in paint.

use gpui::{DispatchPhase, Entity, Hitbox, Pixels, ScrollEvent, Window, px};

use crate::domain::geometry::{Point, Px};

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
