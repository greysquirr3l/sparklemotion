//! Clip regions pushed onto and popped from the display list.

use super::geometry::{Point, Rect, RoundedRect, Size};
use super::ids::NodeId;
use super::path::Path;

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
}

/// The scroll state of a clipping scroll container.
///
/// The builder has already moved the content by `offset`, so a backend paints the items as they
/// are. The application layer owns the offset: it changes it and rebuilds, or moves the content
/// itself, and uses `content_size` to bound the scroll range and size a scrollbar.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ScrollRegion {
    /// How far the content is scrolled, in CSS pixels, never negative.
    pub offset: Point,
    /// The size of the scrollable overflow area.
    pub content_size: Size,
}

/// Starts a clip; items up to the matching [`PopClipItem`] are clipped.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PushClipItem {
    /// The node that owns the clip.
    pub node: NodeId,
    /// The clip region.
    pub shape: ClipShape,
    /// Set when the clip is a scroll container (`overflow: scroll` or `auto`, or a programmatic
    /// scroll of `hidden`).
    pub scroll: Option<ScrollRegion>,
}

/// Ends the innermost open clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PopClipItem {
    /// The node that owns the clip.
    pub node: NodeId,
}
