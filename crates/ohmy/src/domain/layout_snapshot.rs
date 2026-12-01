//! Where the engine put each element box after layout.

use super::geometry::Rect;
use super::ids::NodeId;

/// The border box of one element, in CSS pixels relative to the viewport origin.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct NodeBox {
    /// The element.
    pub node: NodeId,
    /// Its border box.
    pub rect: Rect,
}

/// The element boxes of one laid-out document, in document order.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LayoutSnapshot {
    boxes: Vec<NodeBox>,
}

impl LayoutSnapshot {
    /// Wraps the boxes of a document in document order.
    #[must_use]
    pub const fn new(boxes: Vec<NodeBox>) -> Self {
        Self { boxes }
    }

    /// The boxes in document order.
    #[must_use]
    pub fn boxes(&self) -> &[NodeBox] {
        &self.boxes
    }

    /// The border box of an element, if it has one.
    #[must_use]
    pub fn rect_of(&self, node: NodeId) -> Option<Rect> {
        self.boxes.iter().find(|b| b.node == node).map(|b| b.rect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_box_by_node() {
        let rect = Rect::from_xywh(1.0, 2.0, 3.0, 4.0);
        let snap = LayoutSnapshot::new(vec![NodeBox {
            node: NodeId(7),
            rect,
        }]);
        assert_eq!(snap.rect_of(NodeId(7)), Some(rect));
        assert_eq!(snap.rect_of(NodeId(8)), None);
        assert_eq!(snap.boxes().len(), 1);
    }
}
