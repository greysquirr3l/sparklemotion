//! Native views in `<gpui-view>` slots: laid out at the slot's box in prepaint, in the same
//! frame as the document layout they follow, and painted when the painter reaches the slot in
//! paint order.
//!
//! Each view is wrapped in a box of the slot's size that blocks the mouse (but not the wheel)
//! for what lies under it, so a click on the view does not also reach the document, and a wheel
//! over a view that does not scroll still scrolls the document.
//!
//! What the view inherits from the document: the clips around the slot (as a content mask, for
//! painting and hit testing) and the opacity of the groups it sits in. Not inherited:
//! transforms (a view is drawn upright at the slot's transformed box's position, unrotated),
//! filters, blend modes and masks. A view never paints into a raster: in a group that is
//! rasterised, it paints above the group.

use std::collections::HashMap;

use gpui::{
    AnyElement, AnyView, App, AvailableSpace, Bounds, ContentMask, InteractiveElement as _,
    IntoElement as _, ParentElement as _, Pixels, Point, Size, Styled as _, Window, div, point, px,
    size,
};

use crate::application::present_frame::Frame;
use crate::domain::geometry::Rect;
use crate::domain::ids::NodeId;
use crate::domain::item::DisplayItem;
use crate::domain::region;
use crate::domain::slot::SlotName;

/// A view laid out at its slot for this frame.
pub(super) struct PlacedSlot {
    node: NodeId,
    element: AnyElement,
}

/// A document rectangle in window coordinates.
fn window_bounds(origin: Point<Pixels>, rect: Rect) -> Bounds<Pixels> {
    Bounds {
        origin: point(
            origin.x + px(rect.origin.x.0),
            origin.y + px(rect.origin.y.0),
        ),
        size: size(px(rect.size.width.0), px(rect.size.height.0)),
    }
}

/// Lays out the mounted views at the slots of `frame`, whose document origin is at `origin` in
/// the window and which shows inside `visible`. Each name is placed once, at its first slot in
/// paint order; a later slot with the same name stays empty.
pub(super) fn prepaint(
    frame: &Frame,
    origin: Point<Pixels>,
    visible: Bounds<Pixels>,
    views: &HashMap<SlotName, AnyView>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<PlacedSlot> {
    let mut placed = Vec::new();
    if views.is_empty() {
        return placed;
    }
    let mut used = std::collections::HashSet::new();
    // The opacity and visible area at each depth of the list.
    let mut scopes: Vec<(f32, Bounds<Pixels>)> = vec![(1.0, visible)];
    for item in frame.flat.items() {
        let (alpha, clip) = scopes.last().copied().unwrap_or((1.0, visible));
        match item {
            DisplayItem::PushClip(push) => {
                let clip = region::clip_bounds(&push.shape)
                    .map_or(clip, |rect| clip.intersect(&window_bounds(origin, rect)));
                scopes.push((alpha, clip));
            }
            DisplayItem::PushStackingContext(context) => {
                scopes.push((alpha * context.opacity.get(), clip));
            }
            DisplayItem::PopClip(_) | DisplayItem::PopStackingContext(_) => {
                if scopes.len() > 1 {
                    scopes.pop();
                }
            }
            DisplayItem::Slot(slot) => {
                let Some(view) = views.get(&slot.slot) else {
                    continue;
                };
                if !used.insert(slot.slot.clone()) {
                    continue;
                }
                let bounds = window_bounds(origin, slot.rect);
                let mut element = div()
                    .w(bounds.size.width)
                    .h(bounds.size.height)
                    .opacity(alpha)
                    .block_mouse_except_scroll()
                    .child(view.clone())
                    .into_any_element();
                let space = Size {
                    width: AvailableSpace::Definite(bounds.size.width),
                    height: AvailableSpace::Definite(bounds.size.height),
                };
                window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                    element.prepaint_as_root(bounds.origin, space, window, cx);
                });
                placed.push(PlacedSlot {
                    node: slot.node,
                    element,
                });
            }
            DisplayItem::Fill(_)
            | DisplayItem::Border(_)
            | DisplayItem::BoxShadow(_)
            | DisplayItem::GlyphRun(_)
            | DisplayItem::Image(_)
            | DisplayItem::Path(_) => {}
        }
    }
    placed
}

/// Paints the view placed at the slot of `node`, if one was.
pub(super) fn paint(placed: &mut [PlacedSlot], node: NodeId, window: &mut Window, cx: &mut App) {
    if let Some(slot) = placed.iter_mut().find(|slot| slot.node == node) {
        slot.element.paint(window, cx);
    }
}
