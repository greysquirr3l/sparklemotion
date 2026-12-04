//! Clip regions: the shapes of the clip table, and the push and pop pairs of a flat list.

use super::geometry::{Rect, RoundedRect};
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
