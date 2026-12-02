//! A display list whose clips and stacking contexts are known to be balanced.

use super::ids::{NodeId, ResourceId};
use super::item::DisplayItem;
use super::resources::ResourceTable;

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
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScopeKind {
    Clip,
    StackingContext,
}

/// An ordered list of display items with balanced push and pop pairs.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "Vec<DisplayItem>", into = "Vec<DisplayItem>")
)]
pub struct DisplayList(Vec<DisplayItem>);

impl DisplayList {
    /// Parses a list of items, checking that every clip and stacking context is closed in
    /// order by a pop with the same node.
    ///
    /// # Errors
    ///
    /// Returns [`DisplayListError`] for a pop that does not match the innermost open scope, or
    /// for scopes left open at the end.
    pub fn new(items: Vec<DisplayItem>) -> Result<Self, DisplayListError> {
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
                | DisplayItem::Path(_) => continue,
            };
            match open.pop() {
                Some((kind, node)) if kind == closes.0 && node == closes.1 => {}
                _ => return Err(DisplayListError::MismatchedPop { index }),
            }
        }
        if open.is_empty() {
            Ok(Self(items))
        } else {
            Err(DisplayListError::UnclosedScope { open: open.len() })
        }
    }

    /// The resource ids that items refer to but `resources` does not hold, in first-use order
    /// and without repeats. Empty means every font and image the list needs is present.
    #[must_use]
    pub fn missing_resources(&self, resources: &ResourceTable) -> Vec<ResourceId> {
        let mut missing: Vec<ResourceId> = Vec::new();
        for item in &self.0 {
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
                | DisplayItem::PopStackingContext(_) => continue,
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

    /// The items in paint order.
    #[must_use]
    pub fn items(&self) -> &[DisplayItem] {
        &self.0
    }
}

impl TryFrom<Vec<DisplayItem>> for DisplayList {
    type Error = DisplayListError;
    fn try_from(items: Vec<DisplayItem>) -> Result<Self, Self::Error> {
        Self::new(items)
    }
}

impl From<DisplayList> for Vec<DisplayItem> {
    fn from(list: DisplayList) -> Self {
        list.0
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
            scroll: None,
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
}
