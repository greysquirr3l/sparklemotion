//! Scroll snapping: where a scrolling container may come to rest.
//!
//! CSS Scroll Snap 1 leaves the choice of a snap position to the user agent, but it pins down
//! what one must do: a mandatory container rests on a snap position, a proximity container rests
//! on one when it ends near one, and a relative scroll stops at the first snap area marked
//! `scroll-snap-stop: always` that it would otherwise pass over.
//!
//! The rules here are that reading:
//!
//! - A mandatory container never rests between snap positions. A scroll moves it to the next
//!   position in the direction of the scroll, so a carousel advances one item per scroll and
//!   never comes to rest halfway.
//! - A proximity container moves freely and comes to rest on the nearest position when the
//!   scroll ends, which is why a small scroll comes back where it came from and a long one
//!   advances.
//! - An absolute scroll (a scrollbar drag, `scrollTo`, Home and End) takes the nearest
//!   position, whichever way it points, because it has no direction.
//!
//! Everything here is a pure function of the numbers it is given, so the same scroll always
//! snaps the same way and a test can say what it will do.

use super::geometry::{Px, Rect, Size};
use super::ids::NodeId;
use super::spatial::SpatialId;

/// An axis of a scroll container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Axis {
    /// The horizontal axis.
    X,
    /// The vertical axis.
    Y,
}

/// Where a snap area sits in the snapport when the container is snapped to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SnapAlign {
    /// The area is not a snap area on this axis.
    None,
    /// The start of the area meets the start of the snapport.
    Start,
    /// The centre of the area meets the centre of the snapport.
    Center,
    /// The end of the area meets the end of the snapport.
    End,
}

/// Whether a scroll may pass over a snap area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SnapStop {
    /// The scroll may pass over the area.
    Normal,
    /// The scroll stops at the area.
    Always,
}

/// How a container snaps on one axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SnapType {
    /// The axis does not snap.
    None,
    /// The axis snaps when the container ends near a snap position.
    Proximity,
    /// The axis always rests on a snap position.
    Mandatory,
}

/// How a scroll moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScrollKind {
    /// The scroll goes to a place, so the direction does not matter.
    Absolute,
    /// The scroll moves from where the container is, so the direction does.
    Relative,
}

/// A snap area: an element that a container snaps to.
///
/// The area is the element's border box, in the coordinates of the container's content, so the
/// same numbers describe it whichever way the container scrolls.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapTarget {
    /// The element.
    pub node: NodeId,
    /// How it aligns on the horizontal axis.
    pub x: SnapAlign,
    /// How it aligns on the vertical axis.
    pub y: SnapAlign,
    /// Whether a scroll may pass over it.
    pub stop: SnapStop,
    /// Its box, in the coordinates of the container's content.
    pub area: Rect,
}

impl SnapTarget {
    /// The offset at which the area is aligned in `snapport`, or `None` when it is not a
    /// snap area on that axis.
    ///
    /// The snapport is in the coordinates of the container's content, so its origin says how
    /// far the snapport sits from the start of the scrollport. That is what `scroll-padding`
    /// moves it by, and what the area has to clear to be aligned.
    #[must_use]
    pub fn aligned_offset(&self, axis: Axis, snapport: Rect) -> Option<Px> {
        let (align, (start, end), (port_start, port_size)) = match axis {
            Axis::X => (
                self.x,
                (self.area.origin.x, self.area.right()),
                (snapport.origin.x, snapport.size.width),
            ),
            Axis::Y => (
                self.y,
                (self.area.origin.y, self.area.bottom()),
                (snapport.origin.y, snapport.size.height),
            ),
        };
        match align {
            SnapAlign::None => None,
            SnapAlign::Start => Some(Px(start.0 - port_start.0)),
            SnapAlign::Center => Some(Px(
                port_size.0.mul_add(-0.5, f32::midpoint(start.0, end.0)) - port_start.0
            )),
            SnapAlign::End => Some(Px(end.0 - port_start.0 - port_size.0)),
        }
    }
}

/// A container that snaps: a scroll container with snap areas in it.
#[derive(Debug, Clone, PartialEq)]
pub struct SnapContainer {
    /// The element that scrolls.
    pub node: NodeId,
    /// The scroll frame the container scrolls in.
    pub frame: SpatialId,
    /// Its snapport, in the coordinates of the container's content: the scrollport less the
    /// `scroll-padding` on each side. Its origin says how far the snapport sits from the
    /// start of the scrollport.
    pub snapport: Rect,
    /// The largest offset it can scroll to on each axis. A snap position outside the range is
    /// unreachable, and the container ignores it.
    pub max: Size,
    /// How it snaps on the horizontal axis.
    pub x: SnapType,
    /// How it snaps on the vertical axis.
    pub y: SnapType,
    /// Its snap areas, in tree order.
    pub targets: Vec<SnapTarget>,
}

impl SnapContainer {
    /// How the container snaps on `axis`.
    #[must_use]
    pub const fn type_on(&self, axis: Axis) -> SnapType {
        match axis {
            Axis::X => self.x,
            Axis::Y => self.y,
        }
    }

    /// The size of its snapport on `axis`.
    #[must_use]
    pub const fn size_on(&self, axis: Axis) -> Px {
        match axis {
            Axis::X => self.snapport.size.width,
            Axis::Y => self.snapport.size.height,
        }
    }

    /// The largest offset it can scroll to on `axis`.
    #[must_use]
    pub const fn max_on(&self, axis: Axis) -> Px {
        match axis {
            Axis::X => self.max.width,
            Axis::Y => self.max.height,
        }
    }

    /// The offsets its areas align at on `axis`, smallest first, each with the element it
    /// belongs to.
    #[must_use]
    pub fn positions(&self, axis: Axis) -> Vec<(Px, NodeId)> {
        let max = self.max_on(axis);
        let mut positions: Vec<(Px, NodeId)> = self
            .targets
            .iter()
            .filter_map(|target| {
                target
                    .aligned_offset(axis, self.snapport)
                    .map(|offset| (offset, target.node))
            })
            // A position the container cannot scroll to is unreachable, and it ignores it.
            .filter(|(offset, _)| offset.0 >= 0.0 && offset.0 <= max.0)
            .collect();
        positions.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        positions
    }

    /// The offsets of the areas a scroll may not pass over, smallest first.
    #[must_use]
    pub fn barriers(&self, axis: Axis) -> Vec<Px> {
        let mut barriers: Vec<Px> = self
            .targets
            .iter()
            .filter(|target| target.stop == SnapStop::Always)
            .filter_map(|target| target.aligned_offset(axis, self.snapport))
            .collect();
        barriers.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        barriers
    }
}

/// The position nearest to `end` among `candidates`, preferring the one further along the
/// direction of the scroll when two are equally near.
fn nearest(candidates: &[(Px, NodeId)], end: Px, forward: bool) -> Option<Px> {
    let mut best: Option<(f32, Px)> = None;
    for (offset, _) in candidates {
        let distance = (offset.0 - end.0).abs();
        let nearer = match best {
            None => true,
            Some((best_distance, best_offset)) => match distance.total_cmp(&best_distance) {
                std::cmp::Ordering::Less => true,
                std::cmp::Ordering::Greater => false,
                std::cmp::Ordering::Equal => {
                    if forward {
                        offset.0 > best_offset.0
                    } else {
                        offset.0 < best_offset.0
                    }
                }
            },
        };
        if nearer {
            best = Some((distance, *offset));
        }
    }
    best.map(|(_, offset)| offset)
}

/// The offset a scroll may not pass: the first area marked `scroll-snap-stop: always` between
/// `from` and `to`, if the scroll would pass one.
fn barrier_between(
    container: &SnapContainer,
    axis: Axis,
    from: Px,
    to: Px,
    forward: bool,
) -> Option<Px> {
    container
        .barriers(axis)
        .into_iter()
        .filter(|barrier| {
            let past_from = if forward {
                barrier.0 > from.0
            } else {
                barrier.0 < from.0
            };
            let before_to = if forward {
                barrier.0 <= to.0
            } else {
                barrier.0 >= to.0
            };
            past_from && before_to
        })
        .min_by(|a, b| {
            let da = (a.0 - from.0).abs();
            let db = (b.0 - from.0).abs();
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })
}

/// The offset a scroll of `container` on `axis` may reach.
///
/// A mandatory container rests on a snap position, so the offset moves to the next position in
/// the direction of the scroll; a proximity container moves freely. Either way a scroll that
/// would pass over an area marked `scroll-snap-stop: always` stops there.
///
/// `current` is where the container is now and `wanted` is where the scroll would take it
/// without snapping.
///
/// ```
/// use sparklemotion::domain::geometry::{Px, Rect};
/// use sparklemotion::domain::ids::NodeId;
/// use sparklemotion::domain::snap::{Axis, SnapAlign, SnapContainer, SnapStop, SnapTarget, SnapType};
/// use sparklemotion::domain::spatial::SpatialId;
///
/// let container = SnapContainer {
///     node: NodeId(1),
///     frame: SpatialId(1),
///     snapport: Rect::from_xywh(0.0, 0.0, 100.0, 100.0),
///     max: sparklemotion::domain::geometry::Size::new(Px(1000.0), Px(1000.0)),
///     x: SnapType::None,
///     y: SnapType::Mandatory,
///     targets: vec![SnapTarget {
///         node: NodeId(2),
///         x: SnapAlign::None,
///         y: SnapAlign::Start,
///         stop: SnapStop::Normal,
///         area: Rect::from_xywh(0.0, 100.0, 100.0, 100.0),
///     }],
/// };
/// let reached = sparklemotion::domain::snap::clamp_to_snap(
///     &container,
///     Axis::Y,
///     Px(0.0),
///     Px(10.0),
///     sparklemotion::domain::snap::ScrollKind::Relative,
/// );
/// assert_eq!(reached, Px(100.0), "a mandatory container advances one position");
/// ```
#[must_use]
pub fn clamp_to_snap(
    container: &SnapContainer,
    axis: Axis,
    current: Px,
    wanted: Px,
    kind: ScrollKind,
) -> Px {
    if container.type_on(axis) == SnapType::None {
        return wanted;
    }
    let positions = container.positions(axis);
    if positions.is_empty() {
        // Nothing aligns on this axis, so there is nothing to snap to.
        return wanted;
    }
    let forward = wanted.0 >= current.0;
    let chosen = match container.type_on(axis) {
        SnapType::None | SnapType::Proximity => wanted,
        SnapType::Mandatory => match kind {
            // An absolute scroll goes to a place, so it takes the position nearest to it,
            // whichever way it points.
            ScrollKind::Absolute => nearest(&positions, wanted, forward),
            // A relative scroll moves from where the container is, so it takes the next
            // position in that direction, and always makes progress.
            ScrollKind::Relative => {
                // The next position in the direction of the scroll, so the container
                // always makes progress and never rests between positions.
                let ahead: Vec<(Px, NodeId)> = positions
                    .iter()
                    .copied()
                    .filter(|(offset, _)| {
                        if forward {
                            offset.0 > current.0
                        } else {
                            offset.0 < current.0
                        }
                    })
                    .collect();
                if ahead.is_empty() {
                    nearest(&positions, wanted, forward)
                } else {
                    nearest(&ahead, wanted, forward)
                }
            }
        }
        .unwrap_or(wanted),
    };
    match kind {
        // An absolute scroll goes to a place, so it passes over whatever is in the way.
        ScrollKind::Absolute => chosen,
        // A relative scroll stops at the first area it may not pass over.
        ScrollKind::Relative => {
            barrier_between(container, axis, current, chosen, forward).unwrap_or(chosen)
        }
    }
}

/// The offset a scroll of `container` on `axis` comes to rest at once it has stopped.
///
/// A proximity container rests on the nearest position; a mandatory container is already
/// resting on one and has nothing to do. `from` is where the scroll started, which is the
/// direction of travel when the container ended where it started.
///
/// ```
/// use sparklemotion::domain::geometry::{Px, Rect};
/// use sparklemotion::domain::ids::NodeId;
/// use sparklemotion::domain::snap::{Axis, SnapAlign, SnapContainer, SnapStop, SnapTarget, SnapType};
/// use sparklemotion::domain::spatial::SpatialId;
///
/// let container = SnapContainer {
///     node: NodeId(1),
///     frame: SpatialId(1),
///     snapport: Rect::from_xywh(0.0, 0.0, 100.0, 100.0),
///     max: sparklemotion::domain::geometry::Size::new(Px(1000.0), Px(1000.0)),
///     x: SnapType::None,
///     y: SnapType::Proximity,
///     targets: vec![
///         SnapTarget {
///             node: NodeId(2),
///             x: SnapAlign::None,
///             y: SnapAlign::Start,
///             stop: SnapStop::Normal,
///             area: Rect::from_xywh(0.0, 0.0, 100.0, 100.0),
///         },
///         SnapTarget {
///             node: NodeId(3),
///             x: SnapAlign::None,
///             y: SnapAlign::Start,
///             stop: SnapStop::Normal,
///             area: Rect::from_xywh(0.0, 100.0, 100.0, 100.0),
///         },
///     ],
/// };
/// let rest = sparklemotion::domain::snap::settle(&container, Axis::Y, Px(0.0), Px(10.0));
/// assert_eq!(rest, Some(Px(0.0)), "a small scroll comes back where it came from");
/// ```
#[must_use]
pub fn settle(container: &SnapContainer, axis: Axis, from: Px, current: Px) -> Option<Px> {
    if container.type_on(axis) != SnapType::Proximity {
        return None;
    }
    let positions = container.positions(axis);
    if positions.is_empty() {
        return None;
    }
    let forward = current.0 >= from.0;
    nearest(&positions, current, forward)
}

#[cfg(test)]
mod tests;
