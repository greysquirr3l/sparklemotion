//! The display item enum. Every consumer matches it exhaustively, so a new item kind forces
//! each backend and the classifier to handle it.

use super::border::BorderItem;
use super::clip::{PopClipItem, PushClipItem};
use super::fill::FillItem;
use super::ids::NodeId;
use super::image::ImageItem;
use super::path::PathItem;
use super::shadow::BoxShadowItem;
use super::stacking::{PopStackingContextItem, PushStackingContextItem};
use super::text::GlyphRunItem;

/// One instruction in a display list.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DisplayItem {
    /// A solid or gradient fill.
    Fill(FillItem),
    /// A border.
    Border(BorderItem),
    /// Box shadows.
    BoxShadow(BoxShadowItem),
    /// Shaped text.
    GlyphRun(GlyphRunItem),
    /// An image.
    Image(ImageItem),
    /// A filled or stroked path.
    Path(PathItem),
    /// Start of a clip.
    PushClip(PushClipItem),
    /// End of a clip.
    PopClip(PopClipItem),
    /// Start of a stacking context.
    PushStackingContext(PushStackingContextItem),
    /// End of a stacking context.
    PopStackingContext(PopStackingContextItem),
}

impl DisplayItem {
    /// The node the item was built from.
    #[must_use]
    pub const fn node(&self) -> NodeId {
        match self {
            Self::Fill(i) => i.node,
            Self::Border(i) => i.node,
            Self::BoxShadow(i) => i.node,
            Self::GlyphRun(i) => i.node,
            Self::Image(i) => i.node,
            Self::Path(i) => i.node,
            Self::PushClip(i) => i.node,
            Self::PopClip(i) => i.node,
            Self::PushStackingContext(i) => i.node,
            Self::PopStackingContext(i) => i.node,
        }
    }

    /// True for items that paint pixels, false for clip and stacking-context markers.
    #[must_use]
    pub const fn is_paint(&self) -> bool {
        match self {
            Self::Fill(_)
            | Self::Border(_)
            | Self::BoxShadow(_)
            | Self::GlyphRun(_)
            | Self::Image(_)
            | Self::Path(_) => true,
            Self::PushClip(_)
            | Self::PopClip(_)
            | Self::PushStackingContext(_)
            | Self::PopStackingContext(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::clip::PopClipItem;
    use crate::domain::color::Rgba;
    use crate::domain::fill::{Fill, FillItem};
    use crate::domain::geometry::RoundedRect;

    #[test]
    fn node_and_paint_kind_come_from_the_variant() {
        let fill = DisplayItem::Fill(FillItem {
            node: NodeId(3),
            shape: RoundedRect::default(),
            fill: Fill::Solid(Rgba::BLACK),
        });
        let pop = DisplayItem::PopClip(PopClipItem { node: NodeId(4) });
        assert_eq!((fill.node(), fill.is_paint()), (NodeId(3), true));
        assert_eq!((pop.node(), pop.is_paint()), (NodeId(4), false));
    }
}
