//! The spatial tree and the clip table of a display list.
//!
//! Borrowed from `WebRender`'s spatial tree and clip chains. Every item names a spatial node, and
//! its coordinates are local to that node; a scroll frame moves everything under it by its
//! offset, so scrolling changes one entry of the table and none of the items. Every item also
//! names the innermost clip that applies to it, and the clip names its parent, so an item's clips
//! come from the table and not from where it sits in paint order. A box painted inside a
//! stacking-context group that is not its containing block (an absolutely positioned tooltip
//! inside an `opacity` wrapper) keeps the clips of its containing block.
//!
//! Stacking contexts stay as push and pop items, because groups nest for compositing.
//!
//! Tables are ordered so that a parent comes before its children; [`DisplayList`] checks that,
//! which also rules out cycles.
//!
//! [`DisplayList`]: super::display_list::DisplayList

use super::clip::ClipShape;
use super::geometry::{Point, Px, Rect, Size};
use super::ids::NodeId;
use super::stacking::Transform;

/// An index into the spatial table. [`SpatialId::ROOT`] is always present.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SpatialId(pub u32);

impl SpatialId {
    /// The root node: the viewport.
    pub const ROOT: Self = Self(0);

    fn index(self) -> usize {
        usize::try_from(self.0).unwrap_or(usize::MAX)
    }
}

/// An index into the clip table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ClipId(pub u32);

impl ClipId {
    fn index(self) -> usize {
        usize::try_from(self.0).unwrap_or(usize::MAX)
    }
}

/// The distances a sticky box keeps from the edges of its scrollport. `None` is `auto`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct StickyInsets {
    /// `top`.
    pub top: Option<Px>,
    /// `right`.
    pub right: Option<Px>,
    /// `bottom`.
    pub bottom: Option<Px>,
    /// `left`.
    pub left: Option<Px>,
}

/// What a spatial node does to the coordinates of what is under it.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SpatialKind {
    /// The viewport. Content under it does not move when the document scrolls, which is where
    /// `position: fixed` content sits.
    Root {
        /// The viewport, in CSS pixels.
        viewport: Rect,
    },
    /// A transformed box. The stacking context of the same node applies the transform to its
    /// group; the frame records it so a point can be mapped into the box without the items.
    ReferenceFrame {
        /// The transform, in the coordinates of the parent node.
        transform: Transform,
    },
    /// A scroll container. Everything under it moves by `-offset`.
    Scroll {
        /// The scrollport (the padding box), in the coordinates of the parent node.
        scrollport: Rect,
        /// The size of the scrollable overflow.
        content_size: Size,
        /// How far the content is scrolled, never negative.
        offset: Point,
    },
    /// A `position: sticky` box. It moves to keep its insets inside the scrollport of the
    /// nearest scroll frame, without leaving `constraint`.
    Sticky {
        /// The box's border box where layout put it, in the coordinates of the parent node.
        frame: Rect,
        /// The insets it keeps.
        insets: StickyInsets,
        /// The content box of its containing block, which it never leaves.
        constraint: Rect,
    },
}

/// One entry of the spatial table.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SpatialNode {
    /// The parent, `None` only for the root.
    pub parent: Option<SpatialId>,
    /// The element the node was made for.
    pub node: NodeId,
    /// What the node does.
    pub kind: SpatialKind,
}

impl SpatialNode {
    /// The root node over a viewport.
    #[must_use]
    pub const fn root(node: NodeId, viewport: Rect) -> Self {
        Self {
            parent: None,
            node,
            kind: SpatialKind::Root { viewport },
        }
    }
}

/// One entry of the clip table: a shape in the coordinates of a spatial node, inside its parent
/// clip.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ClipNode {
    /// The enclosing clip, if any.
    pub parent: Option<ClipId>,
    /// The spatial node the shape's coordinates are local to.
    pub spatial: SpatialId,
    /// The element that clips.
    pub node: NodeId,
    /// The region.
    pub shape: ClipShape,
}

/// Where an item sits: the spatial node its coordinates are local to and the innermost clip
/// that applies to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Place {
    /// The spatial node.
    pub spatial: SpatialId,
    /// The innermost clip, `None` for an unclipped item.
    pub clip: Option<ClipId>,
}

/// Why a spatial or clip table does not hold together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SpatialError {
    /// The first entry is not a root, or a later one is.
    #[error("spatial node {index} is misplaced: the root comes first and only once")]
    Root {
        /// The offending entry.
        index: usize,
    },
    /// A spatial node's parent does not come before it.
    #[error("spatial node {index} names a parent that does not come before it")]
    SpatialParent {
        /// The offending entry.
        index: usize,
    },
    /// A clip's parent does not come before it, or its spatial node does not exist.
    #[error("clip {index} names a parent or spatial node that is not in the table")]
    ClipParent {
        /// The offending entry.
        index: usize,
    },
    /// An item names a spatial node or clip that is not in the table.
    #[error("item {index} is placed on a spatial node or clip that is not in the table")]
    Place {
        /// The offending item.
        index: usize,
    },
    /// There is not one place per item.
    #[error("{places} places for {items} items")]
    Count {
        /// How many items.
        items: usize,
        /// How many places.
        places: usize,
    },
}

/// Checks the tables: one root first, every parent before its child, every clip on an existing
/// spatial node, and every place naming entries that exist.
///
/// # Errors
///
/// Returns the first problem found as a [`SpatialError`].
pub fn validate(
    spatial: &[SpatialNode],
    clips: &[ClipNode],
    places: &[Place],
    items: usize,
) -> Result<(), SpatialError> {
    if places.len() != items {
        return Err(SpatialError::Count {
            items,
            places: places.len(),
        });
    }
    for (index, node) in spatial.iter().enumerate() {
        let is_root = matches!(node.kind, SpatialKind::Root { viewport: _ });
        if is_root != (index == 0) || node.parent.is_none() != (index == 0) {
            return Err(SpatialError::Root { index });
        }
        if let Some(parent) = node.parent
            && parent.index() >= index
        {
            return Err(SpatialError::SpatialParent { index });
        }
    }
    if spatial.is_empty() {
        return Err(SpatialError::Root { index: 0 });
    }
    for (index, clip) in clips.iter().enumerate() {
        let parent_ok = clip.parent.is_none_or(|p| p.index() < index);
        if !parent_ok || clip.spatial.index() >= spatial.len() {
            return Err(SpatialError::ClipParent { index });
        }
    }
    for (index, place) in places.iter().enumerate() {
        let clip_ok = place.clip.is_none_or(|c| c.index() < clips.len());
        if !clip_ok || place.spatial.index() >= spatial.len() {
            return Err(SpatialError::Place { index });
        }
    }
    Ok(())
}

/// How far each spatial node moves what is under it, in root coordinates.
///
/// The moves come from scrolling and sticky positioning. Transforms are left to the stacking
/// contexts that carry them, so the moves compose by addition.
///
/// The table must be valid (see [`validate`]); a parent that is out of order counts as the root.
#[must_use]
pub fn offsets(spatial: &[SpatialNode]) -> Vec<Point> {
    let mut moved: Vec<Point> = Vec::with_capacity(spatial.len());
    // The part of each node's coordinate space that shows through the nearest scrollport.
    let mut visible: Vec<Rect> = Vec::with_capacity(spatial.len());
    for node in spatial {
        let parent = node.parent.map_or(0, SpatialId::index);
        let base = moved.get(parent).copied().unwrap_or_default();
        let seen = visible.get(parent).copied().unwrap_or_default();
        let (offset, view) = match node.kind {
            SpatialKind::Root { viewport } => (Point::default(), viewport),
            SpatialKind::ReferenceFrame { transform: _ } => (base, seen),
            SpatialKind::Scroll {
                scrollport,
                offset,
                content_size: _,
            } => (
                add(base, negate(offset)),
                Rect::new(add(scrollport.origin, offset), scrollport.size),
            ),
            SpatialKind::Sticky {
                frame,
                insets,
                constraint,
            } => {
                let shift = sticky_shift(frame, insets, constraint, seen);
                (
                    add(base, shift),
                    Rect::new(add(seen.origin, negate(shift)), seen.size),
                )
            }
        };
        moved.push(offset);
        visible.push(view);
    }
    moved
}

fn add(a: Point, b: Point) -> Point {
    Point::new(a.x + b.x, a.y + b.y)
}

fn negate(p: Point) -> Point {
    Point::new(Px(-p.x.0), Px(-p.y.0))
}

/// How far a sticky box moves on one axis: `start`/`end` are its edges, `low`/`high` the
/// visible range, `min`/`max` the constraint.
#[expect(
    clippy::too_many_arguments,
    reason = "one axis of the sticky algorithm, named as in the spec"
)]
fn sticky_axis(
    start: f32,
    end: f32,
    low: f32,
    high: f32,
    min: f32,
    max: f32,
    before: Option<Px>,
    after: Option<Px>,
) -> f32 {
    let mut shift = 0.0_f32;
    if let Some(inset) = before {
        let line = low + inset.0;
        if start < line {
            shift = (line - start).min(max - end).max(0.0);
        }
    }
    if let Some(inset) = after {
        let line = high - inset.0;
        if end + shift > line {
            shift = (line - end).max(min - start).min(shift);
        }
    }
    if shift.is_finite() { shift } else { 0.0 }
}

/// The move that keeps a sticky box inside `view` by its insets, without leaving `constraint`
/// (CSS Positioned Layout 3, section 3.4).
#[must_use]
pub fn sticky_shift(frame: Rect, insets: StickyInsets, constraint: Rect, view: Rect) -> Point {
    let dx = sticky_axis(
        frame.origin.x.0,
        frame.right().0,
        view.origin.x.0,
        view.right().0,
        constraint.origin.x.0,
        constraint.right().0,
        insets.left,
        insets.right,
    );
    let dy = sticky_axis(
        frame.origin.y.0,
        frame.bottom().0,
        view.origin.y.0,
        view.bottom().0,
        constraint.origin.y.0,
        constraint.bottom().0,
        insets.top,
        insets.bottom,
    );
    Point::new(Px(dx), Px(dy))
}

/// The clips from the outermost to `clip`, following parents. A table that is out of order
/// stops the walk rather than looping.
#[must_use]
pub fn chain(clips: &[ClipNode], clip: Option<ClipId>) -> Vec<ClipId> {
    let mut out = Vec::new();
    let mut current = clip;
    while let Some(id) = current {
        out.push(id);
        current = clips
            .get(id.index())
            .and_then(|c| c.parent)
            .filter(|p| p.index() < id.index());
    }
    out.reverse();
    out
}

/// The scroll range of a scroll frame: how far its offset may go on each axis.
#[must_use]
pub fn scroll_range(scrollport: Rect, content_size: Size) -> Size {
    Size::new(
        Px((content_size.width.0 - scrollport.size.width.0).max(0.0)),
        Px((content_size.height.0 - scrollport.size.height.0).max(0.0)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> SpatialNode {
        SpatialNode::root(NodeId(1), Rect::from_xywh(0.0, 0.0, 100.0, 100.0))
    }

    fn scroll(parent: u32, y: f32) -> SpatialNode {
        SpatialNode {
            parent: Some(SpatialId(parent)),
            node: NodeId(2),
            kind: SpatialKind::Scroll {
                scrollport: Rect::from_xywh(0.0, 10.0, 100.0, 50.0),
                content_size: Size::new(Px(100.0), Px(300.0)),
                offset: Point::new(Px(0.0), Px(y)),
            },
        }
    }

    #[test]
    fn scroll_frames_add_up() {
        let table = [root(), scroll(0, 20.0), scroll(1, 5.0)];
        let moved = offsets(&table);
        assert_eq!(moved.get(2).map(|p| p.y.0), Some(-25.0));
        assert_eq!(moved.first().map(|p| p.y.0), Some(0.0));
    }

    #[test]
    fn a_sticky_box_holds_its_top_inset_until_its_container_ends() {
        let sticky = |parent: u32| SpatialNode {
            parent: Some(SpatialId(parent)),
            node: NodeId(3),
            kind: SpatialKind::Sticky {
                frame: Rect::from_xywh(0.0, 40.0, 100.0, 10.0),
                insets: StickyInsets {
                    top: Some(Px(0.0)),
                    ..StickyInsets::default()
                },
                constraint: Rect::from_xywh(0.0, 0.0, 100.0, 120.0),
            },
        };
        // Scrolled 20: the scrollport shows 30..80 of the content, the box at 40 is in view.
        let moved = offsets(&[root(), scroll(0, 20.0), sticky(1)]);
        assert_eq!(moved.get(2).map(|p| p.y.0), Some(-20.0));
        // Scrolled 60: the view starts at 70, so the box moves down 30 to stay at its top.
        let moved = offsets(&[root(), scroll(0, 60.0), sticky(1)]);
        assert_eq!(moved.get(2).map(|p| p.y.0), Some(-60.0 + 30.0));
        // Scrolled 200: the container ends at 120, so the box stops at 110.
        let moved = offsets(&[root(), scroll(0, 200.0), sticky(1)]);
        assert_eq!(moved.get(2).map(|p| p.y.0), Some(-200.0 + 70.0));
    }

    #[test]
    fn validation_wants_ordered_tables() {
        let place = [Place::default()];
        assert_eq!(validate(&[root()], &[], &place, 1), Ok(()));
        assert_eq!(
            validate(&[root(), scroll(1, 0.0)], &[], &place, 1),
            Err(SpatialError::SpatialParent { index: 1 })
        );
        assert_eq!(
            validate(&[scroll(0, 0.0)], &[], &place, 1),
            Err(SpatialError::Root { index: 0 })
        );
        assert_eq!(
            validate(&[root()], &[], &place, 2),
            Err(SpatialError::Count {
                items: 2,
                places: 1
            })
        );
        let far = [Place {
            spatial: SpatialId(4),
            clip: None,
        }];
        assert_eq!(
            validate(&[root()], &[], &far, 1),
            Err(SpatialError::Place { index: 0 })
        );
        let looped = ClipNode {
            parent: Some(ClipId(0)),
            spatial: SpatialId::ROOT,
            node: NodeId(1),
            shape: ClipShape::Rect(Rect::default()),
        };
        assert_eq!(
            validate(&[root()], &[looped], &place, 1),
            Err(SpatialError::ClipParent { index: 0 })
        );
    }

    mod sticky_props {
        use super::*;
        use proptest::prelude::*;

        fn rect() -> impl Strategy<Value = Rect> {
            (
                0.0_f32..400.0,
                0.0_f32..400.0,
                1.0_f32..200.0,
                1.0_f32..200.0,
            )
                .prop_map(|(x, y, w, h)| Rect::from_xywh(x, y, w, h))
        }

        proptest! {
            // A sticky box that fits its constraint never leaves it, and one already inside the
            // view by its inset does not move.
            #[test]
            fn a_sticky_box_stays_in_its_constraint(
                frame in rect(),
                view in rect(),
                pad in 0.0_f32..300.0,
                top in proptest::option::of(0.0_f32..50.0),
                bottom in proptest::option::of(0.0_f32..50.0),
            ) {
                let constraint = Rect::from_xywh(
                    frame.origin.x.0 - pad,
                    frame.origin.y.0 - pad,
                    2.0f32.mul_add(pad, frame.size.width.0),
                    2.0f32.mul_add(pad, frame.size.height.0),
                );
                let insets = StickyInsets { top: top.map(Px), bottom: bottom.map(Px), ..StickyInsets::default() };
                let shift = sticky_shift(frame, insets, constraint, view);
                let moved_top = frame.origin.y.0 + shift.y.0;
                prop_assert!(moved_top >= constraint.origin.y.0 - 1e-3);
                prop_assert!(moved_top + frame.size.height.0 <= constraint.bottom().0 + 1e-3);
                prop_assert!(shift.x.0.abs() < f32::EPSILON);
                let inside_top = top.is_none_or(|t| frame.origin.y.0 >= view.origin.y.0 + t);
                let inside_bottom = bottom.is_none_or(|b| frame.bottom().0 <= view.bottom().0 - b);
                if inside_top && inside_bottom {
                    prop_assert!(shift.y.0.abs() < f32::EPSILON);
                }
            }
        }
    }

    #[test]
    fn chains_run_outermost_first() {
        let clip = |parent: Option<u32>| ClipNode {
            parent: parent.map(ClipId),
            spatial: SpatialId::ROOT,
            node: NodeId(1),
            shape: ClipShape::Rect(Rect::default()),
        };
        let table = [clip(None), clip(Some(0)), clip(Some(1))];
        assert_eq!(
            chain(&table, Some(ClipId(2))),
            [ClipId(0), ClipId(1), ClipId(2)]
        );
        assert_eq!(chain(&table, None), []);
    }
}
