//! Clip regions: the shapes of the clip table, and the push and pop pairs of a flat list.

use std::sync::Arc;

use super::geometry::{Rect, RoundedRect};
use super::ids::NodeId;
use super::path::Path;
use super::text::GlyphRunItem;

/// The region later items are clipped to.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ClipShape {
    /// An axis-aligned rectangle (`overflow: hidden`, `clip`).
    Rect(Rect),
    /// A rectangle with rounded corners (`overflow: hidden` with `border-radius`).
    Rounded(RoundedRect),
    /// An arbitrary path (`clip-path`).
    Path(Path),
    /// The glyphs of some text (`background-clip: text`).
    Text(TextClip),
}

/// The glyphs a background is cut to, for `background-clip: text`.
///
/// The region is the outlines of the runs' glyphs, inside `bounds`. Only a rasteriser can draw
/// it; a painter without one paints the runs in a colour of the background instead.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TextClip {
    /// The runs whose glyph outlines form the region. Only their font, size, glyphs, origin,
    /// synthesis and variations matter; colours and decorations do not clip.
    pub runs: Arc<[GlyphRunItem]>,
    /// The area the clipped background covers, which the region never leaves.
    pub bounds: Rect,
}

/// Starts a clip; items up to the matching [`PopClipItem`] are clipped.
///
/// The engine places clips in the clip table of a list; push and pop pairs are what
/// [`DisplayList::resolved`](super::display_list::DisplayList::resolved) opens for them.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PushClipItem {
    /// The node that owns the clip.
    pub node: NodeId,
    /// The clip region.
    pub shape: ClipShape,
}

/// Ends the innermost open clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PopClipItem {
    /// The node that owns the clip.
    pub node: NodeId,
}
