//! Raster images placed in the display list.

use super::geometry::{CornerRadii, Rect};
use super::ids::{NodeId, ResourceId};

/// How an image fits its box (`object-fit`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ImageFit {
    /// Stretch to the box, ignoring aspect ratio.
    Fill,
    /// Scale to fit inside the box, keeping aspect ratio.
    Contain,
    /// Scale to cover the box, keeping aspect ratio, cropping the overflow.
    Cover,
    /// Draw at the natural size.
    None,
    /// Like `None` or `Contain`, whichever is smaller.
    ScaleDown,
}

/// An image drawn into a box.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ImageItem {
    /// The node this item was built from.
    pub node: NodeId,
    /// The image, held in the resource table.
    pub resource: ResourceId,
    /// The box the image is drawn into.
    pub rect: Rect,
    /// How the image fits the box.
    pub fit: ImageFit,
    /// Corner rounding applied to the image only.
    pub radii: CornerRadii,
}
