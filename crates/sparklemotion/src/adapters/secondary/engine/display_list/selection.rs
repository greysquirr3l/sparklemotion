//! The highlight behind selected text.
//!
//! Blitz keeps the text selection as byte ranges of inline layouts; the builder paints each
//! range's boxes, from Parley's selection geometry, behind the text of its inline root.

use blitz_dom::NodeId;
use parley::{Affinity, Cursor, Layout, Selection};

use crate::adapters::secondary::engine::query::domain_id;
use crate::domain::color::Rgba;
use crate::domain::fill::{Fill, FillItem};
use crate::domain::geometry::{Point, Rect, RoundedRect};
use crate::domain::item::DisplayItem;

use super::Ctx;
use super::geometry::finite;

/// The selection colour: the light-theme `Highlight` system colour.
fn highlight() -> Rgba {
    Rgba::srgb8(0xb4, 0xd5, 0xfe, 0xff)
}

/// The selected byte ranges, by inline root.
pub(super) fn ranges(doc: &blitz_dom::BaseDocument) -> Vec<(NodeId, usize, usize)> {
    doc.get_text_selection_ranges()
}

/// Emits the highlight of `root`'s selected range, if it has one, under its text at `origin`.
pub(super) fn emit(
    ctx: &mut Ctx<'_>,
    layout: &Layout<blitz_dom::node::TextBrush>,
    root: NodeId,
    origin: Point,
) {
    let Some(&(_, start, end)) = ctx.selection.iter().find(|(n, _, _)| *n == root) else {
        return;
    };
    let scale = layout.scale();
    if start >= end || !(scale.is_finite() && scale > 0.0) {
        return;
    }
    let selection = Selection::new(
        Cursor::from_byte_index(layout, start, Affinity::Downstream),
        Cursor::from_byte_index(layout, end, Affinity::Upstream),
    );
    #[expect(clippy::cast_possible_truncation, reason = "layout values fit f32")]
    let boxes: Vec<Rect> = selection
        .geometry(layout)
        .into_iter()
        .map(|(b, _)| {
            Rect::from_xywh(
                origin.x.0 + finite(b.x0 as f32 / scale),
                origin.y.0 + finite(b.y0 as f32 / scale),
                finite((b.x1 - b.x0) as f32 / scale),
                finite((b.y1 - b.y0) as f32 / scale),
            )
        })
        .collect();
    for rect in boxes {
        ctx.emit(DisplayItem::Fill(FillItem {
            node: domain_id(root),
            shape: RoundedRect::square(rect),
            fill: Fill::Solid(highlight()),
        }));
    }
}
