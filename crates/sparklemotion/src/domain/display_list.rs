//! A display list whose stacking contexts are balanced and whose items are placed in a valid
//! spatial tree and clip table.
//!
//! The engine builds lists in the placed form: each item's coordinates are local to a spatial
//! node and its clips come from the clip table (see [`spatial`](super::spatial)). Paint backends
//! walk the flat form, where every item is in root coordinates and clips are push and pop pairs;
//! [`DisplayList::resolved`] turns one into the other at paint time, after the latest scroll
//! offsets.

use std::borrow::Cow;

use super::binding::BoundValue;
use super::clip::{PopClipItem, PushClipItem};
use super::geometry::{Point, Px, Rect};
use super::ids::{NodeId, ResourceId};
use super::item::DisplayItem;
use super::region;
use super::resources::ResourceTable;
use super::spatial::{
    self, ClipId, ClipNode, Place, SpatialError, SpatialId, SpatialKind, SpatialNode,
};
use super::stacking::{Opacity, Transform};
use super::transform::Affine2;

/// Why a list of items is not a valid display list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DisplayListError {
    /// A pop item has no open scope of the same kind and node to close.
    #[error("item {index} closes a scope that is not the innermost open one")]
    MismatchedPop {
        /// Position of the offending item.
        index: usize,
    },
    /// The list ended with scopes still open.
    #[error("{open} scope(s) were never closed")]
    UnclosedScope {
        /// How many scopes were left open.
        open: usize,
    },
    /// An item refers to a font or image the resource table does not hold.
    #[error("an item refers to resource {} that is not in the table", id.0)]
    MissingResource {
        /// The absent id.
        id: ResourceId,
    },
    /// The spatial tree, the clip table or the places do not hold together.
    #[error(transparent)]
    Spatial(#[from] SpatialError),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScopeKind {
    Clip,
    StackingContext,
}

/// An ordered list of display items with balanced push and pop pairs, each placed on a spatial
/// node and a clip.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "Parts", into = "Parts"))]
pub struct DisplayList {
    items: Vec<DisplayItem>,
    places: Vec<Place>,
    spatial: Vec<SpatialNode>,
    clips: Vec<ClipNode>,
}

/// The fields of a [`DisplayList`], as they are serialised.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Parts {
    /// The items in paint order.
    pub items: Vec<DisplayItem>,
    /// One place per item.
    pub places: Vec<Place>,
    /// The spatial tree, root first.
    pub spatial: Vec<SpatialNode>,
    /// The clip table.
    pub clips: Vec<ClipNode>,
}

impl Default for DisplayList {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            places: Vec::new(),
            spatial: vec![default_root()],
            clips: Vec::new(),
        }
    }
}

const fn default_root() -> SpatialNode {
    SpatialNode::root(NodeId(0), Rect::from_xywh(0.0, 0.0, 0.0, 0.0))
}

fn check_scopes(items: &[DisplayItem]) -> Result<(), DisplayListError> {
    let mut open: Vec<(ScopeKind, NodeId)> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let closes = match item {
            DisplayItem::PushClip(i) => {
                open.push((ScopeKind::Clip, i.node));
                continue;
            }
            DisplayItem::PushStackingContext(i) => {
                open.push((ScopeKind::StackingContext, i.node));
                continue;
            }
            DisplayItem::PopClip(i) => (ScopeKind::Clip, i.node),
            DisplayItem::PopStackingContext(i) => (ScopeKind::StackingContext, i.node),
            DisplayItem::Fill(_)
            | DisplayItem::Border(_)
            | DisplayItem::BoxShadow(_)
            | DisplayItem::GlyphRun(_)
            | DisplayItem::Image(_)
            | DisplayItem::Path(_)
            | DisplayItem::Slot(_) => continue,
        };
        match open.pop() {
            Some((kind, node)) if kind == closes.0 && node == closes.1 => {}
            _ => return Err(DisplayListError::MismatchedPop { index }),
        }
    }
    if open.is_empty() {
        Ok(())
    } else {
        Err(DisplayListError::UnclosedScope { open: open.len() })
    }
}

impl DisplayList {
    /// Parses a flat list of items, checking that every clip and stacking context is closed in
    /// order by a pop with the same node. Every item sits on the root, unclipped by the table.
    ///
    /// # Errors
    ///
    /// Returns [`DisplayListError`] for a pop that does not match the innermost open scope, or
    /// for scopes left open at the end.
    pub fn new(items: Vec<DisplayItem>) -> Result<Self, DisplayListError> {
        check_scopes(&items)?;
        Ok(Self {
            places: vec![Place::default(); items.len()],
            items,
            spatial: vec![default_root()],
            clips: Vec::new(),
        })
    }

    /// Parses a placed list: the items, one place per item, the spatial tree (root first, each
    /// parent before its children) and the clip table (each parent before its children).
    ///
    /// ```
    /// use sparklemotion::domain::display_list::{DisplayList, Parts};
    /// use sparklemotion::domain::geometry::{Point, Px, Rect, Size};
    /// use sparklemotion::domain::ids::NodeId;
    /// use sparklemotion::domain::spatial::{Place, SpatialId, SpatialKind, SpatialNode};
    ///
    /// let root = SpatialNode::root(NodeId(1), Rect::from_xywh(0.0, 0.0, 100.0, 100.0));
    /// let scroller = SpatialNode {
    ///     parent: Some(SpatialId::ROOT),
    ///     node: NodeId(2),
    ///     kind: SpatialKind::Scroll {
    ///         scrollport: Rect::from_xywh(0.0, 0.0, 100.0, 50.0),
    ///         content_size: Size::new(Px(100.0), Px(200.0)),
    ///         offset: Point::new(Px(0.0), Px(30.0)),
    ///     },
    /// };
    /// let list = DisplayList::placed(Parts {
    ///     items: Vec::new(),
    ///     places: Vec::new(),
    ///     spatial: vec![root, scroller],
    ///     clips: Vec::new(),
    /// })
    /// .expect("valid");
    /// assert_eq!(list.spatial_offsets()[1].y, Px(-30.0));
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`DisplayListError`] for unbalanced stacking contexts or clips, and
    /// [`DisplayListError::Spatial`] for tables out of order or places that name missing
    /// entries.
    pub fn placed(parts: Parts) -> Result<Self, DisplayListError> {
        check_scopes(&parts.items)?;
        spatial::validate(
            &parts.spatial,
            &parts.clips,
            &parts.places,
            parts.items.len(),
        )?;
        Ok(Self {
            items: parts.items,
            places: parts.places,
            spatial: parts.spatial,
            clips: parts.clips,
        })
    }

    /// The resource ids that items refer to but `resources` does not hold, in first-use order
    /// and without repeats. Empty means every font and image the list needs is present.
    #[must_use]
    pub fn missing_resources(&self, resources: &ResourceTable) -> Vec<ResourceId> {
        let mut missing: Vec<ResourceId> = Vec::new();
        for item in &self.items {
            let id = match item {
                DisplayItem::GlyphRun(run) => run.font,
                DisplayItem::Image(image) => image.resource,
                DisplayItem::Fill(_)
                | DisplayItem::Border(_)
                | DisplayItem::BoxShadow(_)
                | DisplayItem::Path(_)
                | DisplayItem::PushClip(_)
                | DisplayItem::PopClip(_)
                | DisplayItem::PushStackingContext(_)
                | DisplayItem::PopStackingContext(_)
                | DisplayItem::Slot(_) => continue,
            };
            if !resources.contains(id) && !missing.contains(&id) {
                missing.push(id);
            }
        }
        missing
    }

    /// Checks that every font and image the items refer to is in `resources`.
    ///
    /// # Errors
    ///
    /// Returns the first missing id as [`DisplayListError::MissingResource`].
    pub fn validate_resources(&self, resources: &ResourceTable) -> Result<(), DisplayListError> {
        self.missing_resources(resources)
            .first()
            .map_or(Ok(()), |id| {
                Err(DisplayListError::MissingResource { id: *id })
            })
    }

    /// The items in paint order, in the coordinates of their spatial nodes.
    #[must_use]
    pub fn items(&self) -> &[DisplayItem] {
        &self.items
    }

    /// Where each item sits, one entry per item.
    #[must_use]
    pub fn places(&self) -> &[Place] {
        &self.places
    }

    /// The spatial tree, root first.
    #[must_use]
    pub fn spatial(&self) -> &[SpatialNode] {
        &self.spatial
    }

    /// The clip table.
    #[must_use]
    pub fn clips(&self) -> &[ClipNode] {
        &self.clips
    }

    /// How far each spatial node moves what is under it, in root coordinates.
    #[must_use]
    pub fn spatial_offsets(&self) -> Vec<Point> {
        spatial::offsets(&self.spatial)
    }

    /// The scroll frame made for `node`, if it scrolls.
    #[must_use]
    pub fn scroll_frame(&self, node: NodeId) -> Option<SpatialId> {
        self.spatial
            .iter()
            .position(|s| {
                s.node == node
                    && matches!(
                        s.kind,
                        SpatialKind::Scroll {
                            scrollport: _,
                            content_size: _,
                            offset: _
                        }
                    )
            })
            .and_then(|i| u32::try_from(i).ok())
            .map(SpatialId)
    }

    /// Scrolls a scroll frame to `offset`, clamped to its scroll range. Items do not change;
    /// the next [`resolved`](Self::resolved) moves them. Returns the offset applied, or `None`
    /// when `frame` is not a scroll frame.
    pub fn set_scroll_offset(&mut self, frame: SpatialId, offset: Point) -> Option<Point> {
        let index = usize::try_from(frame.0).ok()?;
        let SpatialKind::Scroll {
            scrollport,
            content_size,
            offset: current,
        } = &mut self.spatial.get_mut(index)?.kind
        else {
            return None;
        };
        let range = spatial::scroll_range(*scrollport, *content_size);
        let clamp = |v: f32, max: f32| {
            if v.is_finite() {
                v.clamp(0.0, max)
            } else {
                0.0
            }
        };
        *current = Point::new(
            Px(clamp(offset.x.0, range.width.0)),
            Px(clamp(offset.y.0, range.height.0)),
        );
        Some(*current)
    }

    /// Gives `node`'s stacking context the value an animation binds, without a new list: its
    /// group opacity, or its transform (and the reference frame that records it). The next
    /// [`resolved`](Self::resolved) paints with it. Returns false when `node` has no stacking
    /// context here.
    ///
    /// ```
    /// use sparklemotion::domain::binding::BoundValue;
    /// use sparklemotion::domain::display_list::DisplayList;
    /// use sparklemotion::domain::geometry::Rect;
    /// use sparklemotion::domain::ids::NodeId;
    /// use sparklemotion::domain::item::DisplayItem;
    /// use sparklemotion::domain::stacking::{PopStackingContextItem, PushStackingContextItem};
    ///
    /// let mut list = DisplayList::new(vec![
    ///     DisplayItem::PushStackingContext(PushStackingContextItem::plain(NodeId(4), Rect::default())),
    ///     DisplayItem::PopStackingContext(PopStackingContextItem { node: NodeId(4) }),
    /// ])
    /// .expect("balanced");
    /// assert!(list.bind(NodeId(4), &BoundValue::Opacity(0.25)));
    /// assert!(!list.bind(NodeId(5), &BoundValue::Opacity(0.25)));
    /// ```
    pub fn bind(&mut self, node: NodeId, value: &BoundValue) -> bool {
        let mut transform = None;
        for item in &mut self.items {
            let DisplayItem::PushStackingContext(push) = item else {
                continue;
            };
            if push.node != node {
                continue;
            }
            match value {
                BoundValue::Opacity(v) => push.opacity = Opacity::new(*v),
                // A frame binds the matrix that parts make; parts alone have no origin.
                BoundValue::Parts(_) => return false,
                BoundValue::Transform(local) => {
                    let o = push.border_box.rect.origin;
                    let document = Transform::Affine(
                        Affine2::translate(-o.x.0, -o.y.0)
                            .then(*local)
                            .then(Affine2::translate(o.x.0, o.y.0)),
                    );
                    push.transform = document;
                    transform = Some(document);
                }
            }
            if transform.is_none() && matches!(value, BoundValue::Opacity(_)) {
                return true;
            }
        }
        let Some(document) = transform else {
            return false;
        };
        for spatial in &mut self.spatial {
            if spatial.node == node
                && let SpatialKind::ReferenceFrame { transform } = &mut spatial.kind
            {
                *transform = document;
            }
        }
        true
    }

    /// The list in flat form: every item moved into root coordinates by its spatial node, and
    /// each item's clips opened around it as push and pop pairs. A list with no clips and no
    /// moves is returned as it is.
    ///
    /// Clips that were open when a stacking context started stay open until it ends, because
    /// a group cannot leave a clip that encloses it. An item inside a group whose own clips do
    /// not include them (a box whose containing block is outside a clipped group) is clipped by
    /// both.
    #[must_use]
    pub fn resolved(&self) -> Cow<'_, Self> {
        let moved = self.spatial_offsets();
        let still = moved.iter().all(|p| p.x.0 == 0.0 && p.y.0 == 0.0);
        if self.clips.is_empty() && still {
            return Cow::Borrowed(self);
        }
        let mut flat = Flatten {
            list: self,
            moved: &moved,
            out: Vec::with_capacity(self.items.len()),
            open: Vec::new(),
            floors: Vec::new(),
        };
        for (item, place) in self.items.iter().zip(&self.places) {
            flat.item(item, *place);
        }
        flat.close_to(0);
        let items = flat.out;
        Cow::Owned(Self {
            places: vec![Place::default(); items.len()],
            items,
            spatial: self.spatial.first().copied().into_iter().collect(),
            clips: Vec::new(),
        })
    }
}

/// The state of [`DisplayList::resolved`].
struct Flatten<'a> {
    list: &'a DisplayList,
    moved: &'a [Point],
    out: Vec<DisplayItem>,
    /// The table clips open now, innermost last.
    open: Vec<ClipId>,
    /// How many clips were open when each enclosing scope started.
    floors: Vec<usize>,
}

impl Flatten<'_> {
    fn shift(&self, spatial: SpatialId) -> Point {
        usize::try_from(spatial.0)
            .ok()
            .and_then(|i| self.moved.get(i))
            .copied()
            .unwrap_or_default()
    }

    fn floor(&self) -> usize {
        self.floors.last().copied().unwrap_or(0)
    }

    fn close_to(&mut self, depth: usize) {
        while self.open.len() > depth {
            let Some(id) = self.open.pop() else { break };
            let node = self.clip(id).map_or(NodeId(0), |c| c.node);
            self.out.push(DisplayItem::PopClip(PopClipItem { node }));
        }
    }

    fn clip(&self, id: ClipId) -> Option<&ClipNode> {
        usize::try_from(id.0)
            .ok()
            .and_then(|i| self.list.clips.get(i))
    }

    /// Opens and closes table clips so the open ones are `clip`'s chain, keeping those the
    /// enclosing scope started with.
    fn sync(&mut self, clip: Option<ClipId>) {
        let want = spatial::chain(&self.list.clips, clip);
        let common = self
            .open
            .iter()
            .zip(&want)
            .take_while(|(a, b)| a == b)
            .count();
        self.close_to(common.max(self.floor()));
        let start = if self.open.len() == common {
            common
        } else {
            // The scope's clips diverge from the item's; keep them and add the item's own.
            want.iter()
                .position(|id| !self.open.contains(id))
                .unwrap_or(want.len())
        };
        for id in want.into_iter().skip(start) {
            let Some(node) = self.clip(id) else { continue };
            let by = self.shift(node.spatial);
            let push = DisplayItem::PushClip(PushClipItem {
                node: node.node,
                shape: node.shape.clone(),
            });
            self.out.push(region::translated(&push, by.x.0, by.y.0));
            self.open.push(id);
        }
    }

    fn item(&mut self, item: &DisplayItem, place: Place) {
        match item {
            DisplayItem::PopClip(_) | DisplayItem::PopStackingContext(_) => {
                let floor = self.floor();
                self.close_to(floor);
                self.floors.pop();
                self.out.push(item.clone());
            }
            DisplayItem::PushClip(_) | DisplayItem::PushStackingContext(_) => {
                self.sync(place.clip);
                self.push_moved(item, place.spatial);
                self.floors.push(self.open.len());
            }
            DisplayItem::Fill(_)
            | DisplayItem::Border(_)
            | DisplayItem::BoxShadow(_)
            | DisplayItem::GlyphRun(_)
            | DisplayItem::Image(_)
            | DisplayItem::Path(_)
            | DisplayItem::Slot(_) => {
                self.sync(place.clip);
                self.push_moved(item, place.spatial);
            }
        }
    }

    fn push_moved(&mut self, item: &DisplayItem, spatial: SpatialId) {
        let by = self.shift(spatial);
        if by.x.0 == 0.0 && by.y.0 == 0.0 {
            self.out.push(item.clone());
        } else {
            self.out.push(region::translated(item, by.x.0, by.y.0));
        }
    }
}

impl TryFrom<Parts> for DisplayList {
    type Error = DisplayListError;
    fn try_from(parts: Parts) -> Result<Self, Self::Error> {
        Self::placed(parts)
    }
}

impl From<DisplayList> for Parts {
    fn from(list: DisplayList) -> Self {
        Self {
            items: list.items,
            places: list.places,
            spatial: list.spatial,
            clips: list.clips,
        }
    }
}

impl From<DisplayList> for Vec<DisplayItem> {
    fn from(list: DisplayList) -> Self {
        list.items
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::clip::{ClipShape, PopClipItem, PushClipItem};
    use crate::domain::color::Rgba;
    use crate::domain::geometry::{CornerRadii, Point, Px, Rect};
    use crate::domain::image::{ImageFit, ImageItem};
    use crate::domain::resources::{FontData, Resource};
    use crate::domain::stacking::{PopStackingContextItem, PushStackingContextItem};
    use crate::domain::text::GlyphRunItem;

    fn push_clip(n: u64) -> DisplayItem {
        DisplayItem::PushClip(PushClipItem {
            node: NodeId(n),
            shape: ClipShape::Rect(Rect::default()),
        })
    }

    fn pop_clip(n: u64) -> DisplayItem {
        DisplayItem::PopClip(PopClipItem { node: NodeId(n) })
    }

    fn push_ctx(n: u64) -> DisplayItem {
        DisplayItem::PushStackingContext(PushStackingContextItem::plain(NodeId(n), Rect::default()))
    }

    fn pop_ctx(n: u64) -> DisplayItem {
        DisplayItem::PopStackingContext(PopStackingContextItem { node: NodeId(n) })
    }

    #[test]
    fn accepts_nested_balanced_scopes() {
        let list = DisplayList::new(vec![push_ctx(1), push_clip(2), pop_clip(2), pop_ctx(1)]);
        assert_eq!(list.map(|l| l.items().len()), Ok(4));
    }

    #[test]
    fn rejects_crossed_scopes() {
        let list = DisplayList::new(vec![push_ctx(1), push_clip(2), pop_ctx(1), pop_clip(2)]);
        assert_eq!(list, Err(DisplayListError::MismatchedPop { index: 2 }));
    }

    #[test]
    fn rejects_pop_with_wrong_node() {
        let list = DisplayList::new(vec![push_clip(1), pop_clip(2)]);
        assert_eq!(list, Err(DisplayListError::MismatchedPop { index: 1 }));
    }

    fn glyphs(font: u64) -> DisplayItem {
        DisplayItem::GlyphRun(GlyphRunItem {
            node: NodeId(1),
            font: ResourceId(font),
            synthesis: crate::domain::font::FontSynthesis::NONE,
            variations: std::sync::Arc::from([]),
            size: Px(12.0),
            origin: Point::default(),
            glyphs: Vec::new(),
            color: Rgba::BLACK,
            decorations: Vec::new(),
            shadows: std::sync::Arc::from([]),
        })
    }

    fn picture(resource: u64) -> DisplayItem {
        DisplayItem::Image(ImageItem {
            node: NodeId(2),
            resource: ResourceId(resource),
            rect: Rect::default(),
            fit: ImageFit::Fill,
            radii: CornerRadii::ZERO,
        })
    }

    #[test]
    fn reports_missing_resources_once_in_first_use_order() {
        let mut table = ResourceTable::new();
        let font = FontData::new(vec![1_u8].into(), 0).map(Resource::Font);
        let Ok(font) = font else {
            panic!("valid font");
        };
        let present = table.insert(font);
        let list = DisplayList::new(vec![
            glyphs(present.0),
            picture(7),
            glyphs(5),
            picture(7),
            glyphs(5),
        ]);
        let Ok(list) = list else {
            panic!("balanced");
        };
        assert_eq!(
            list.missing_resources(&table),
            vec![ResourceId(7), ResourceId(5)]
        );
        assert_eq!(
            list.validate_resources(&table),
            Err(DisplayListError::MissingResource { id: ResourceId(7) })
        );
    }

    #[test]
    fn a_list_without_resource_users_misses_nothing() {
        let table = ResourceTable::new();
        let list = DisplayList::new(vec![push_clip(1), pop_clip(1)]);
        let Ok(list) = list else {
            panic!("balanced");
        };
        assert_eq!(list.missing_resources(&table), Vec::new());
        assert_eq!(list.validate_resources(&table), Ok(()));
    }

    #[test]
    fn rejects_pop_without_push_and_unclosed_push() {
        assert_eq!(
            DisplayList::new(vec![pop_clip(1)]),
            Err(DisplayListError::MismatchedPop { index: 0 })
        );
        assert_eq!(
            DisplayList::new(vec![push_clip(1)]),
            Err(DisplayListError::UnclosedScope { open: 1 })
        );
    }

    mod placed {
        use super::*;
        use crate::domain::fill::{Fill, FillItem};
        use crate::domain::geometry::{Point, Px, Rect, RoundedRect, Size};
        use crate::domain::spatial::{
            ClipId, ClipNode, Place, SpatialId, SpatialKind, SpatialNode,
        };

        fn fill(node: u64, y: f32) -> DisplayItem {
            DisplayItem::Fill(FillItem {
                node: NodeId(node),
                shape: RoundedRect::square(Rect::from_xywh(0.0, y, 10.0, 10.0)),
                fill: Fill::Solid(Rgba::BLACK),
            })
        }

        fn tables() -> (Vec<SpatialNode>, Vec<ClipNode>) {
            let spatial = vec![
                SpatialNode::root(NodeId(1), Rect::from_xywh(0.0, 0.0, 100.0, 100.0)),
                SpatialNode {
                    parent: Some(SpatialId::ROOT),
                    node: NodeId(2),
                    kind: SpatialKind::Scroll {
                        scrollport: Rect::from_xywh(0.0, 0.0, 100.0, 50.0),
                        content_size: Size::new(Px(100.0), Px(200.0)),
                        offset: Point::new(Px(0.0), Px(30.0)),
                    },
                },
            ];
            let clips = vec![ClipNode {
                parent: None,
                spatial: SpatialId::ROOT,
                node: NodeId(2),
                shape: ClipShape::Rect(Rect::from_xywh(0.0, 0.0, 100.0, 50.0)),
            }];
            (spatial, clips)
        }

        fn at(spatial: u32, clip: Option<u32>) -> Place {
            Place {
                spatial: SpatialId(spatial),
                clip: clip.map(ClipId),
            }
        }

        #[test]
        fn resolving_scrolls_items_and_opens_their_clips() {
            let (spatial, clips) = tables();
            let list = DisplayList::placed(Parts {
                items: vec![fill(1, 0.0), fill(3, 40.0), fill(4, 60.0), fill(5, 0.0)],
                places: vec![at(0, None), at(1, Some(0)), at(1, Some(0)), at(0, None)],
                spatial,
                clips,
            })
            .expect("valid");
            let flat = list.resolved();
            let kinds: Vec<String> = flat
                .items()
                .iter()
                .map(|i| match i {
                    DisplayItem::Fill(f) => {
                        format!("fill {} {}", f.node.0, f.shape.rect.origin.y.0)
                    }
                    DisplayItem::PushClip(c) => format!("clip {}", c.node.0),
                    DisplayItem::PopClip(c) => format!("pop {}", c.node.0),
                    _ => "other".to_owned(),
                })
                .collect();
            assert_eq!(
                kinds,
                [
                    "fill 1 0",
                    "clip 2",
                    "fill 3 10",
                    "fill 4 30",
                    "pop 2",
                    "fill 5 0"
                ]
            );
            assert!(DisplayList::new(flat.items().to_vec()).is_ok());
        }

        #[test]
        fn a_group_keeps_the_clips_it_started_in() {
            let (spatial, clips) = tables();
            let list = DisplayList::placed(Parts {
                items: vec![push_ctx(9), fill(3, 0.0), fill(4, 0.0), pop_ctx(9)],
                places: vec![at(0, Some(0)), at(0, None), at(0, Some(0)), at(0, None)],
                spatial,
                clips,
            })
            .expect("valid");
            let flat = list.resolved();
            let tags: Vec<bool> = flat
                .items()
                .iter()
                .map(|i| matches!(i, DisplayItem::PushClip(_) | DisplayItem::PopClip(_)))
                .collect();
            // clip, group, fill, fill, group end, clip end: the clip is not closed inside.
            assert_eq!(tags, [true, false, false, false, false, true]);
        }

        #[test]
        fn scrolling_changes_the_frame_and_not_the_items() {
            let (spatial, clips) = tables();
            let mut list = DisplayList::placed(Parts {
                items: vec![fill(3, 40.0)],
                places: vec![at(1, Some(0))],
                spatial,
                clips,
            })
            .expect("valid");
            let before = list.items().to_vec();
            let frame = list.scroll_frame(NodeId(2)).expect("scrolls");
            let applied = list.set_scroll_offset(frame, Point::new(Px(-4.0), Px(500.0)));
            assert_eq!(applied, Some(Point::new(Px(0.0), Px(150.0))));
            assert_eq!(list.items(), before.as_slice());
            assert_eq!(
                list.set_scroll_offset(SpatialId::ROOT, Point::default()),
                None
            );
        }

        #[test]
        fn a_list_without_tables_resolves_to_itself() {
            let list = DisplayList::new(vec![fill(1, 0.0)]).expect("valid");
            assert!(matches!(list.resolved(), std::borrow::Cow::Borrowed(_)));
        }

        #[test]
        fn placing_on_a_missing_node_is_refused() {
            let (spatial, clips) = tables();
            let result = DisplayList::placed(Parts {
                items: vec![fill(1, 0.0)],
                places: vec![at(7, None)],
                spatial,
                clips,
            });
            assert!(matches!(result, Err(DisplayListError::Spatial(_))));
        }
    }
}
