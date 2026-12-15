//! The display item enum. Every consumer matches it exhaustively, so a new item kind forces
//! each backend and the classifier to handle it.

use super::border::BorderItem;
use super::clip::{PopClipItem, PushClipItem};
use super::fill::FillItem;
use super::ids::{NodeId, ResourceId};
use super::image::ImageItem;
use super::path::PathItem;
use super::shadow::BoxShadowItem;
use super::stacking::{Mask, MaskSource, PopStackingContextItem, PushStackingContextItem};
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
    /// A box where a native view paints.
    Slot(super::slot::SlotItem),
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
            Self::Slot(i) => i.node,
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
            | Self::Path(_)
            | Self::Slot(_) => true,
            Self::PushClip(_)
            | Self::PopClip(_)
            | Self::PushStackingContext(_)
            | Self::PopStackingContext(_) => false,
        }
    }

    /// The font or image the item refers to in its resource table, if any.
    ///
    /// Ids are assigned per table, so the same id can name different bytes in the next build. A
    /// cache that keys on what an item draws has to look the id up and key on the bytes.
    ///
    /// ```
    /// use sparklemotion::domain::geometry::Rect;
    /// use sparklemotion::domain::ids::{NodeId, ResourceId};
    /// use sparklemotion::domain::image::{ImageFit, ImageItem};
    /// use sparklemotion::domain::item::DisplayItem;
    ///
    /// let image = DisplayItem::Image(ImageItem {
    ///     node: NodeId(1),
    ///     resource: ResourceId(4),
    ///     rect: Rect::from_xywh(0.0, 0.0, 8.0, 8.0),
    ///     fit: ImageFit::Fill,
    ///     radii: sparklemotion::domain::geometry::CornerRadii::ZERO,
    /// });
    /// assert_eq!(image.resource(), Some(ResourceId(4)));
    /// ```
    #[must_use]
    pub const fn resource(&self) -> Option<ResourceId> {
        match self {
            Self::GlyphRun(run) => Some(run.font),
            Self::Image(image) => Some(image.resource),
            Self::PushStackingContext(context) => match &context.mask {
                Some(Mask {
                    source: MaskSource::Image(id),
                    rect: _,
                    mode: _,
                }) => Some(*id),
                Some(_) | None => None,
            },
            Self::Fill(_)
            | Self::Border(_)
            | Self::BoxShadow(_)
            | Self::Path(_)
            | Self::PushClip(_)
            | Self::PopClip(_)
            | Self::PopStackingContext(_)
            | Self::Slot(_) => None,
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

    #[test]
    fn only_text_images_and_image_masks_refer_to_resources() {
        use crate::domain::geometry::Rect;
        use crate::domain::stacking::{MaskMode, PushStackingContextItem};

        let fill = DisplayItem::Fill(FillItem {
            node: NodeId(1),
            shape: RoundedRect::default(),
            fill: Fill::Solid(Rgba::BLACK),
        });
        assert_eq!(fill.resource(), None);

        let mut context = PushStackingContextItem::plain(NodeId(2), Rect::default());
        assert_eq!(
            DisplayItem::PushStackingContext(context.clone()).resource(),
            None
        );
        context.mask = Some(Mask {
            source: MaskSource::Image(ResourceId(9)),
            rect: Rect::default(),
            mode: MaskMode::Alpha,
        });
        assert_eq!(
            DisplayItem::PushStackingContext(context.clone()).resource(),
            Some(ResourceId(9))
        );
        context.mask = Some(Mask {
            source: MaskSource::Gradient(Fill::Solid(Rgba::BLACK)),
            rect: Rect::default(),
            mode: MaskMode::Alpha,
        });
        assert_eq!(DisplayItem::PushStackingContext(context).resource(), None);
    }
}
