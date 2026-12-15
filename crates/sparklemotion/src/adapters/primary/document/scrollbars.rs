//! Overlay scrollbars over the document's scroll containers.

use gpui::{Bounds, Pixels, Window, fill, point, px, rgba, size};

use crate::domain::scrollbar::{THICKNESS, thumbs};
use crate::domain::spatial::SpatialNode;

/// Paints a thumb for each scroll container whose content overflows, at `origin`.
pub(super) fn paint(window: &mut Window, origin: gpui::Point<Pixels>, spatial: &[SpatialNode]) {
    for thumb in thumbs(spatial) {
        let bounds = Bounds::new(
            point(
                origin.x + px(thumb.origin.x.0),
                origin.y + px(thumb.origin.y.0),
            ),
            size(px(thumb.size.width.0), px(thumb.size.height.0)),
        );
        window.paint_quad(fill(bounds, rgba(0x0000_0059)).corner_radii(px(THICKNESS / 2.0)));
    }
}
