//! Which scroll frame a wheel or trackpad delta scrolls, and where it ends.
//!
//! The innermost scroll frame under the pointer takes the delta; when it cannot move any
//! further that way, the delta chains to the scroll frame around it, up to the document's. This
//! reads only the spatial table, so a scroll needs no hit test against the engine, no resolve
//! and no display list build.

use super::geometry::{Point, Px, Rect};
use super::spatial::{self, SpatialId, SpatialKind, SpatialNode};

/// A scroll a frame took: which frame, and its offset before and after.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scrolled {
    /// The frame that moved.
    pub frame: SpatialId,
    /// Its offset before.
    pub from: Point,
    /// Its offset after, within its scroll range.
    pub to: Point,
}

fn index(id: SpatialId) -> usize {
    usize::try_from(id.0).unwrap_or(usize::MAX)
}

/// The offset `offset` moved by `by`, clamped to the range of a frame.
fn clamped(offset: Point, by: Point, range: super::geometry::Size) -> Point {
    let axis = |v: f32, d: f32, max: f32| {
        let next = v + d;
        if next.is_finite() {
            next.clamp(0.0, max.max(0.0))
        } else {
            v
        }
    };
    Point::new(
        Px(axis(offset.x.0, by.x.0, range.width.0)),
        Px(axis(offset.y.0, by.y.0, range.height.0)),
    )
}

/// The scroll frame `by` moves when the pointer is at `point`, and its new offset.
///
/// `point` is in root coordinates. `by` is in CSS pixels with positive values scrolling towards the end of the content
/// (down and right). `None` when no frame under the point can move that way.
///
/// ```
/// use sparklemotion::domain::geometry::{Point, Px, Rect, Size};
/// use sparklemotion::domain::ids::NodeId;
/// use sparklemotion::domain::scroll::scroll_target;
/// use sparklemotion::domain::spatial::{SpatialId, SpatialKind, SpatialNode};
///
/// let table = [
///     SpatialNode::root(NodeId(1), Rect::from_xywh(0.0, 0.0, 100.0, 100.0)),
///     SpatialNode {
///         parent: Some(SpatialId::ROOT),
///         node: NodeId(2),
///         kind: SpatialKind::Scroll {
///             scrollport: Rect::from_xywh(0.0, 0.0, 100.0, 50.0),
///             content_size: Size::new(Px(100.0), Px(80.0)),
///             offset: Point::default(),
///         },
///     },
/// ];
/// let moved = scroll_target(&table, Point::new(Px(10.0), Px(10.0)), Point::new(Px(0.0), Px(100.0)));
/// assert_eq!(moved.map(|m| m.to.y), Some(Px(30.0)));
/// ```
#[must_use]
pub fn scroll_target(spatial: &[SpatialNode], point: Point, by: Point) -> Option<Scrolled> {
    let moved = spatial::offsets(spatial);
    let under = |node: &SpatialNode| -> Option<(Rect, super::geometry::Size, Point)> {
        let SpatialKind::Scroll {
            scrollport,
            content_size,
            offset,
        } = node.kind
        else {
            return None;
        };
        let shift = node
            .parent
            .and_then(|p| moved.get(index(p)))
            .copied()
            .unwrap_or_default();
        let port = Rect::new(
            Point::new(scrollport.origin.x + shift.x, scrollport.origin.y + shift.y),
            scrollport.size,
        );
        port.contains(point).then(|| {
            (
                port,
                spatial::scroll_range(scrollport, content_size),
                offset,
            )
        })
    };
    // Descendants come after their ancestors, so the last frame under the point is innermost.
    let innermost = spatial.iter().rposition(|n| under(n).is_some())?;
    let mut current = Some(innermost);
    let mut steps = 0_usize;
    while let Some(at) = current {
        let node = spatial.get(at)?;
        if let Some((_, range, offset)) = under(node) {
            let to = clamped(offset, by, range);
            if to != offset {
                return Some(Scrolled {
                    frame: SpatialId(u32::try_from(at).ok()?),
                    from: offset,
                    to,
                });
            }
        }
        steps = steps.saturating_add(1);
        current = node
            .parent
            .map(index)
            .filter(|&p| p < at && steps <= spatial.len());
    }
    None
}

/// Where a scroll container is and how far it can go: what scroll timelines read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollState {
    /// The current offset.
    pub offset: Point,
    /// The largest offset on each axis.
    pub max: super::geometry::Size,
}

/// The scroll state of the frame made for `node`, if it scrolls.
#[must_use]
pub fn scroll_state(spatial: &[SpatialNode], node: super::ids::NodeId) -> Option<ScrollState> {
    spatial.iter().find_map(|n| match n.kind {
        SpatialKind::Scroll {
            scrollport,
            content_size,
            offset,
        } if n.node == node => Some(ScrollState {
            offset,
            max: spatial::scroll_range(scrollport, content_size),
        }),
        _ => None,
    })
}

/// The innermost scroll frame under `point`, in root coordinates.
///
/// `None` when no frame under the point scrolls. This is the frame a scroll of that point
/// would move, whether or not it can move that way.
#[must_use]
pub fn frame_at(spatial: &[SpatialNode], point: Point) -> Option<SpatialId> {
    let moved = spatial::offsets(spatial);
    let at = spatial.iter().rposition(|node| {
        let SpatialKind::Scroll {
            scrollport,
            content_size: _,
            offset: _,
        } = node.kind
        else {
            return false;
        };
        let shift = node
            .parent
            .and_then(|p| moved.get(index(p)))
            .copied()
            .unwrap_or_default();
        let port = Rect::new(
            Point::new(scrollport.origin.x + shift.x, scrollport.origin.y + shift.y),
            scrollport.size,
        );
        port.contains(point)
    })?;
    Some(SpatialId(u32::try_from(at).ok()?))
}

/// Scrolls `frame` to `to`, in CSS pixels from the start of its content, clamped to its
/// scroll range.
///
/// This is an absolute scroll: it goes to a place rather than moving from one, so a container
/// that snaps takes the position nearest to it, whichever way it points, and passes over the
/// areas marked `scroll-snap-stop: always`.
///
/// `None` when it is not a scroll frame, or when it is already there.
///
/// ```
/// use sparklemotion::domain::geometry::{Point, Px, Rect, Size};
/// use sparklemotion::domain::ids::NodeId;
/// use sparklemotion::domain::scroll::scroll_to;
/// use sparklemotion::domain::spatial::{SpatialId, SpatialKind, SpatialNode};
///
/// let table = [
///     SpatialNode::root(NodeId(1), Rect::from_xywh(0.0, 0.0, 100.0, 100.0)),
///     SpatialNode {
///         parent: Some(SpatialId::ROOT),
///         node: NodeId(2),
///         kind: SpatialKind::Scroll {
///             scrollport: Rect::from_xywh(0.0, 0.0, 100.0, 50.0),
///             content_size: Size::new(Px(100.0), Px(80.0)),
///             offset: Point::default(),
///         },
///     },
/// ];
/// let moved = scroll_to(&table, SpatialId(1), Point::new(Px(0.0), Px(20.0))).expect("scrolls");
/// assert_eq!(moved.to.y, Px(20.0));
/// assert!(
///     scroll_to(&table, SpatialId(1), Point::new(Px(0.0), Px(400.0)))
///         .expect("scrolls")
///         .to
///         .y
///         == Px(30.0),
///     "and it stops at the end of the content"
/// );
/// ```
#[must_use]
pub fn scroll_to(spatial: &[SpatialNode], frame: SpatialId, to: Point) -> Option<Scrolled> {
    let SpatialKind::Scroll {
        scrollport,
        content_size,
        offset,
    } = spatial.get(index(frame))?.kind
    else {
        return None;
    };
    let range = spatial::scroll_range(scrollport, content_size);
    let axis = |v: f32, max: f32| {
        if v.is_finite() {
            v.clamp(0.0, max.max(0.0))
        } else {
            0.0
        }
    };
    let to = Point::new(
        Px(axis(to.x.0, range.width.0)),
        Px(axis(to.y.0, range.height.0)),
    );
    (to != offset).then_some(Scrolled {
        frame,
        from: offset,
        to,
    })
}

/// Scrolls `frame` by `by`, clamped to its range. `None` when it is not a scroll frame or
/// cannot move that way.
#[must_use]
pub fn scroll_frame(spatial: &[SpatialNode], frame: SpatialId, by: Point) -> Option<Scrolled> {
    let SpatialKind::Scroll {
        scrollport,
        content_size,
        offset,
    } = spatial.get(index(frame))?.kind
    else {
        return None;
    };
    let to = clamped(offset, by, spatial::scroll_range(scrollport, content_size));
    (to != offset).then_some(Scrolled {
        frame,
        from: offset,
        to,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::geometry::Size;
    use crate::domain::ids::NodeId;

    fn scroller(parent: u32, port: Rect, content: f32, y: f32) -> SpatialNode {
        SpatialNode {
            parent: Some(SpatialId(parent)),
            node: NodeId(u64::from(parent) + 10),
            kind: SpatialKind::Scroll {
                scrollport: port,
                content_size: Size::new(port.size.width, Px(content)),
                offset: Point::new(Px(0.0), Px(y)),
            },
        }
    }

    fn table(inner_y: f32) -> Vec<SpatialNode> {
        vec![
            SpatialNode::root(NodeId(1), Rect::from_xywh(0.0, 0.0, 200.0, 200.0)),
            scroller(0, Rect::from_xywh(0.0, 0.0, 200.0, 200.0), 1000.0, 0.0),
            scroller(1, Rect::from_xywh(0.0, 50.0, 100.0, 50.0), 150.0, inner_y),
        ]
    }

    const DOWN: Point = Point::new(Px(0.0), Px(40.0));

    #[test]
    fn the_innermost_frame_under_the_pointer_scrolls() {
        let got = scroll_target(&table(0.0), Point::new(Px(10.0), Px(60.0)), DOWN);
        assert_eq!(
            got.map(|s| (s.frame, s.to.y)),
            Some((SpatialId(2), Px(40.0)))
        );
    }

    #[test]
    fn a_frame_at_its_end_hands_the_delta_to_the_one_around_it() {
        let got = scroll_target(&table(100.0), Point::new(Px(10.0), Px(60.0)), DOWN);
        assert_eq!(
            got.map(|s| (s.frame, s.to.y)),
            Some((SpatialId(1), Px(40.0)))
        );
    }

    #[test]
    fn outside_the_inner_frame_the_document_scrolls() {
        let got = scroll_target(&table(0.0), Point::new(Px(150.0), Px(60.0)), DOWN);
        assert_eq!(got.map(|s| s.frame), Some(SpatialId(1)));
    }

    #[test]
    fn a_frame_reports_its_state_and_scrolls_by_id() {
        let t = table(20.0);
        let state = scroll_state(&t, NodeId(11)).expect("scrolls");
        assert_eq!((state.offset.y, state.max.height), (Px(20.0), Px(100.0)));
        assert_eq!(scroll_state(&t, NodeId(99)), None);
        let moved = scroll_frame(&t, SpatialId(2), DOWN).expect("moves");
        assert_eq!(moved.to.y, Px(60.0));
        assert_eq!(
            scroll_frame(&t, SpatialId::ROOT, DOWN),
            None,
            "the root does not scroll"
        );
    }

    #[test]
    fn a_frame_scrolls_to_a_position_and_stops_at_the_end() {
        let t = table(20.0);
        let moved = scroll_to(&t, SpatialId(2), Point::new(Px(0.0), Px(60.0))).expect("moves");
        assert_eq!((moved.from.y, moved.to.y), (Px(20.0), Px(60.0)));
        let end = scroll_to(&t, SpatialId(2), Point::new(Px(0.0), Px(400.0))).expect("moves");
        assert_eq!(
            end.to.y,
            Px(100.0),
            "the content is 150 tall in a 50 tall port"
        );
        assert!(
            scroll_to(&t, SpatialId(2), Point::new(Px(0.0), Px(20.0))).is_none(),
            "a frame that is already there does not move"
        );
        assert!(
            scroll_to(&t, SpatialId::ROOT, Point::new(Px(0.0), Px(20.0))).is_none(),
            "the root does not scroll"
        );
    }

    #[test]
    fn the_innermost_frame_under_the_pointer_is_found() {
        let t = table(0.0);
        assert_eq!(
            frame_at(&t, Point::new(Px(10.0), Px(60.0))),
            Some(SpatialId(2)),
            "the inner scroller"
        );
        assert_eq!(
            frame_at(&t, Point::new(Px(10.0), Px(10.0))),
            Some(SpatialId(1)),
            "and the outer one where the inner is not"
        );
    }

    #[test]
    fn nothing_moves_past_the_start() {
        let up = Point::new(Px(0.0), Px(-10.0));
        assert_eq!(
            scroll_target(&table(0.0), Point::new(Px(10.0), Px(60.0)), up),
            None
        );
    }

    #[test]
    fn a_scrolled_document_moves_the_inner_scrollport_with_it() {
        let mut t = table(0.0);
        if let Some(SpatialKind::Scroll {
            offset,
            scrollport: _,
            content_size: _,
        }) = t.get_mut(1).map(|n| &mut n.kind)
        {
            *offset = Point::new(Px(0.0), Px(50.0));
        }
        // The inner scrollport is now at 0..50 on screen.
        let got = scroll_target(&t, Point::new(Px(10.0), Px(10.0)), DOWN);
        assert_eq!(got.map(|s| s.frame), Some(SpatialId(2)));
    }
}
