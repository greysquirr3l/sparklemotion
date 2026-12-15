//! Find what is at a point, or the nearest ancestor of it that matches a selector.

use crate::domain::geometry::Point;
use crate::domain::ids::NodeId;

/// The engine side of lookups.
pub trait NodeLookup {
    /// The adapter's typed failure.
    type Error;

    /// The topmost element at a point in viewport CSS pixels.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for a document the engine could not lay out.
    fn node_at_point(&self, point: Point) -> Result<Option<NodeId>, Self::Error>;

    /// True when the element matches the selector.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for a selector that does not parse or a node that is gone.
    fn matches(&self, node: NodeId, selector: &str) -> Result<bool, Self::Error>;

    /// The parent element of a node, or `None` at the top of the tree.
    fn parent(&self, node: NodeId) -> Option<NodeId>;
}

/// What a pointer at `point` is over.
///
/// With a selector, the nearest element from the hit one up through its ancestors that
/// matches it (the way a delegated click handler finds its target), or `None` when nothing
/// on that path matches.
///
/// # Errors
///
/// Returns the adapter's error for a selector that does not parse.
///
/// ```
/// use sparklemotion::application::hit_test::{NodeLookup, target_at};
/// use sparklemotion::domain::geometry::{Point, Px};
/// use sparklemotion::domain::ids::NodeId;
///
/// // Node 2 is a child of node 1, and only node 1 is a `.card`.
/// struct Tree;
/// impl NodeLookup for Tree {
///     type Error = ();
///     fn node_at_point(&self, _p: Point) -> Result<Option<NodeId>, ()> {
///         Ok(Some(NodeId(2)))
///     }
///     fn matches(&self, node: NodeId, _selector: &str) -> Result<bool, ()> {
///         Ok(node == NodeId(1))
///     }
///     fn parent(&self, node: NodeId) -> Option<NodeId> {
///         (node == NodeId(2)).then_some(NodeId(1))
///     }
/// }
///
/// let at = Point::new(Px(5.0), Px(5.0));
/// assert_eq!(target_at(&Tree, at, Some(".card")), Ok(Some(NodeId(1))));
/// assert_eq!(target_at(&Tree, at, None), Ok(Some(NodeId(2))));
/// ```
pub fn target_at<L: NodeLookup>(
    lookup: &L,
    point: Point,
    selector: Option<&str>,
) -> Result<Option<NodeId>, L::Error> {
    let Some(hit) = lookup.node_at_point(point)? else {
        return Ok(None);
    };
    let Some(sel) = selector else {
        return Ok(Some(hit));
    };
    let mut current = Some(hit);
    while let Some(node) = current {
        if lookup.matches(node, sel)? {
            return Ok(Some(node));
        }
        current = lookup.parent(node);
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::geometry::Px;

    /// Node 3 (`.a`) is a child of node 2 (`.b`), which is a child of node 1 (`.c`).
    struct Fake;
    impl NodeLookup for Fake {
        type Error = ();
        fn node_at_point(&self, p: Point) -> Result<Option<NodeId>, ()> {
            Ok((p.x.0 < 10.0).then_some(NodeId(3)))
        }
        fn matches(&self, node: NodeId, s: &str) -> Result<bool, ()> {
            match (s, node.0) {
                (".a", 3) | (".b", 2) | (".c", 1) => Ok(true),
                (".a" | ".b" | ".c" | ".none", _) => Ok(false),
                _ => Err(()),
            }
        }
        fn parent(&self, node: NodeId) -> Option<NodeId> {
            (node.0 > 1).then(|| NodeId(node.0 - 1))
        }
    }

    #[test]
    fn walks_up_from_the_hit_to_the_nearest_matching_ancestor() {
        let at = |x: f32, sel| target_at(&Fake, Point::new(Px(x), Px(0.0)), sel);
        assert_eq!(at(1.0, None), Ok(Some(NodeId(3))));
        assert_eq!(at(1.0, Some(".a")), Ok(Some(NodeId(3))));
        assert_eq!(at(1.0, Some(".b")), Ok(Some(NodeId(2))));
        assert_eq!(at(1.0, Some(".c")), Ok(Some(NodeId(1))));
        assert_eq!(at(1.0, Some(".none")), Ok(None));
        assert_eq!(at(1.0, Some("!")), Err(()));
        assert_eq!(at(50.0, None), Ok(None));
        assert_eq!(at(50.0, Some(".a")), Ok(None));
    }
}
