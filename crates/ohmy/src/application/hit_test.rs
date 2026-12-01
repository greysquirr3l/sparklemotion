//! Find what is at a point, or what matches a selector.

use crate::domain::geometry::Point;
use crate::domain::ids::NodeId;

/// The engine side of lookups.
pub trait NodeLookup {
    /// The adapter's typed failure.
    type Error;

    /// The topmost element at a point in viewport CSS pixels.
    fn node_at_point(&self, point: Point) -> Option<NodeId>;

    /// The first element matching a selector.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for a selector that does not parse.
    fn query_selector(&self, selector: &str) -> Result<Option<NodeId>, Self::Error>;
}

/// What a pointer at `point` is over, with the nearest ancestor matching `selector` when one
/// is asked for (the way a delegated click handler finds its target).
///
/// # Errors
///
/// Returns the adapter's error for a selector that does not parse.
pub fn target_at<L: NodeLookup>(
    lookup: &L,
    point: Point,
    selector: Option<&str>,
) -> Result<Option<NodeId>, L::Error> {
    let Some(hit) = lookup.node_at_point(point) else {
        return Ok(None);
    };
    match selector {
        None => Ok(Some(hit)),
        Some(sel) => Ok(lookup.query_selector(sel)?.filter(|found| *found == hit)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::geometry::Px;

    struct Fake;
    impl NodeLookup for Fake {
        type Error = ();
        fn node_at_point(&self, p: Point) -> Option<NodeId> {
            (p.x.0 < 10.0).then_some(NodeId(2))
        }
        fn query_selector(&self, s: &str) -> Result<Option<NodeId>, ()> {
            match s {
                ".a" => Ok(Some(NodeId(2))),
                ".b" => Ok(Some(NodeId(3))),
                _ => Err(()),
            }
        }
    }

    #[test]
    fn narrows_the_hit_by_selector() {
        let at = |x: f32, sel| target_at(&Fake, Point::new(Px(x), Px(0.0)), sel);
        assert_eq!(at(1.0, None), Ok(Some(NodeId(2))));
        assert_eq!(at(1.0, Some(".a")), Ok(Some(NodeId(2))));
        assert_eq!(at(1.0, Some(".b")), Ok(None));
        assert_eq!(at(1.0, Some("!")), Err(()));
        assert_eq!(at(50.0, None), Ok(None));
    }
}
