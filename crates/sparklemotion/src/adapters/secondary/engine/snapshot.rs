//! The border box of every element, computed in one pass over the tree.
//!
//! Asking Blitz for the box of an inline element (`<span>`, `<a>`, `<i>`) walks every line and
//! glyph run of the paragraph that holds it, so asking for every span of a paragraph is
//! quadratic in the number of spans: 20 000 `<span>`s took 7 seconds in a release build, and
//! 30 000 spans in a narrow column 76 seconds. This module reads each paragraph's layout once,
//! hands every run's rectangle to the element that owns it and to the elements above it, and
//! looks the answer up per element. Elements that have a box of their own go through
//! `get_client_bounding_rect`, which is cheap.
//!
//! The numbers are the ones `get_client_bounding_rect` returns. Blitz snaps each fragment to a
//! 1/64 pixel grid before combining them and this snaps after, so a box can differ from
//! [`EngineDocument::rect_of`](super::EngineDocument::rect_of) by 1/64 px.

use std::collections::HashMap;

use blitz_dom::{BaseDocument, BoundingRect, Node, NodeId};
use parley::PositionedLayoutItem;

use crate::domain::geometry::Rect;
use crate::domain::layout_snapshot::{LayoutSnapshot, NodeBox};

use super::query::domain_id;

/// Left, top, right, bottom in the paragraph's own units.
type Edges = [f32; 4];

fn union(into: &mut HashMap<NodeId, Edges>, id: NodeId, e: Edges) {
    into.entry(id)
        .and_modify(|old| {
            old[0] = old[0].min(e[0]);
            old[1] = old[1].min(e[1]);
            old[2] = old[2].max(e[2]);
            old[3] = old[3].max(e[3]);
        })
        .or_insert(e);
}

fn snap(value: f64) -> f64 {
    (value * 64.0).round() / 64.0
}

/// The boxes of every non-atomic inline element in one paragraph, keyed by element.
fn paragraph_boxes(doc: &BaseDocument, root: &Node) -> HashMap<NodeId, BoundingRect> {
    let Some(data) = root
        .element_data()
        .and_then(|e| e.inline_layout_data.as_deref())
    else {
        return HashMap::new();
    };
    let layout = &data.layout;
    let scale = layout.scale();

    let mut owned: HashMap<NodeId, Edges> = HashMap::new();
    for line in layout.lines() {
        let metrics = line.metrics();
        for item in line.items() {
            match item {
                PositionedLayoutItem::GlyphRun(run) => {
                    let left = run.offset();
                    union(
                        &mut owned,
                        run.style().brush.id,
                        [
                            left,
                            metrics.block_min_coord,
                            left + run.advance(),
                            metrics.block_max_coord,
                        ],
                    );
                }
                PositionedLayoutItem::InlineBox(inline_box) => union(
                    &mut owned,
                    NodeId::from_u64(inline_box.id),
                    [
                        inline_box.x,
                        inline_box.y,
                        inline_box.x + inline_box.width,
                        inline_box.y + inline_box.height,
                    ],
                ),
            }
        }
    }

    // Each run belongs to its owner and every element between the owner and the paragraph.
    let mut boxes: HashMap<NodeId, Edges> = HashMap::new();
    for (owner, edges) in owned {
        let mut current = Some(owner);
        while let Some(id) = current.filter(|id| *id != root.id) {
            union(&mut boxes, id, edges);
            current = doc.get_node(id).and_then(|node| node.parent);
        }
    }

    let layout_box = root.unrounded_layout();
    let inset_left = layout_box.padding.left + layout_box.border.left;
    let inset_top = layout_box.padding.top + layout_box.border.top + data.block_offset;
    let (mut x, mut y) = (0.0_f64, 0.0_f64);
    let mut current = Some(root.id);
    while let Some(id) = current {
        let Some(node) = doc.get_node(id) else { break };
        x += f64::from(node.unrounded_layout().location.x) - node.scroll_offset().x;
        y += f64::from(node.unrounded_layout().location.y) - node.scroll_offset().y;
        current = node.containing_block();
    }
    let origin_x = x - doc.viewport_scroll().x;
    let origin_y = y - doc.viewport_scroll().y;

    boxes
        .into_iter()
        .map(|(id, e)| {
            let left = inset_left + e[0] / scale;
            let top = inset_top + e[1] / scale;
            let right = inset_left + e[2] / scale;
            let bottom = inset_top + e[3] / scale;
            (
                id,
                BoundingRect {
                    x: snap(origin_x + f64::from(left)),
                    y: snap(origin_y + f64::from(top)),
                    width: snap(f64::from(right - left)),
                    height: snap(f64::from(bottom - top)),
                },
            )
        })
        .collect()
}

/// True when Blitz would answer for this element from its paragraph's fragments.
fn is_fragmented(node: &Node) -> bool {
    node.is_non_atomic_inline()
        && node
            .inline_root_ancestor()
            .and_then(|root| root.element_data())
            .is_some_and(|e| e.inline_layout_data.is_some())
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "layout values are small CSS pixel counts; f32 is the domain's precision"
)]
const fn rect(b: BoundingRect) -> Rect {
    Rect::from_xywh(b.x as f32, b.y as f32, b.width as f32, b.height as f32)
}

/// Every element's border box, in document order. An element without a box gets an empty rect.
pub(super) fn layout_snapshot_of(doc: &BaseDocument) -> LayoutSnapshot {
    let mut boxes = Vec::new();
    let mut paragraphs: HashMap<NodeId, HashMap<NodeId, BoundingRect>> = HashMap::new();
    let mut stack: Vec<NodeId> = doc.try_root_element().map(|n| n.id).into_iter().collect();
    while let Some(id) = stack.pop() {
        let Some(node) = doc.get_node(id) else {
            continue;
        };
        if node.is_element() {
            let found = if is_fragmented(node) {
                node.inline_root_ancestor().and_then(|root| {
                    paragraphs
                        .entry(root.id)
                        .or_insert_with(|| paragraph_boxes(doc, root))
                        .get(&id)
                        .copied()
                })
            } else {
                doc.get_client_bounding_rect(id)
            };
            boxes.push(NodeBox {
                node: domain_id(id),
                rect: found.map_or_else(Rect::default, rect),
            });
        }
        stack.extend(node.children.iter().rev().copied());
    }
    LayoutSnapshot::new(boxes)
}
