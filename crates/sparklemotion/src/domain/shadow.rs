//! Box shadows and text shadows.

use super::color::Rgba;
use super::geometry::{Px, RoundedRect};
use super::ids::NodeId;

/// Whether a shadow falls outside or inside the box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ShadowKind {
    /// A drop shadow behind the box.
    Outset,
    /// An `inset` shadow inside the padding box.
    Inset,
}

/// One entry of a `box-shadow` list.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ShadowLayer {
    /// Outset or inset.
    pub kind: ShadowKind,
    /// Horizontal offset.
    pub offset_x: Px,
    /// Vertical offset.
    pub offset_y: Px,
    /// Blur radius.
    pub blur: Px,
    /// Spread distance.
    pub spread: Px,
    /// Shadow colour.
    pub color: Rgba,
}

/// All box shadows of one box, first layer on top as in CSS.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BoxShadowItem {
    /// The node this item was built from.
    pub node: NodeId,
    /// The box the shadows are cast by.
    pub shape: RoundedRect,
    /// The layers, in CSS order.
    pub layers: Vec<ShadowLayer>,
}

/// One entry of a `text-shadow` list.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TextShadow {
    /// Horizontal offset.
    pub offset_x: Px,
    /// Vertical offset.
    pub offset_y: Px,
    /// Blur radius.
    pub blur: Px,
    /// Shadow colour.
    pub color: Rgba,
}
