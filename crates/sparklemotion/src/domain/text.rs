//! Shaped text: glyph runs with decorations.

use std::sync::Arc;

use super::color::Rgba;
use super::font::{FontSynthesis, FontVariation};
use super::geometry::{Point, Px};
use super::ids::{GlyphId, NodeId, ResourceId};
use super::shadow::TextShadow;

/// One glyph and where its origin sits relative to the run origin.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PositionedGlyph {
    /// The glyph in the run's font.
    pub id: GlyphId,
    /// Horizontal offset from the run origin.
    pub x: Px,
    /// Vertical offset from the run origin (baseline is zero).
    pub y: Px,
}

/// Which line a decoration draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DecorationLine {
    /// Under the text.
    Underline,
    /// Over the text.
    Overline,
    /// Through the middle of the text.
    LineThrough,
}

/// The stroke style of a decoration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DecorationStyle {
    /// One solid line.
    Solid,
    /// Two parallel lines.
    Double,
    /// Dots.
    Dotted,
    /// Dashes.
    Dashed,
    /// A wavy line.
    Wavy,
}

/// An underline, overline, or strike-through over a stretch of the run.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TextDecoration {
    /// Which line.
    pub line: DecorationLine,
    /// How it is drawn.
    pub style: DecorationStyle,
    /// Line colour.
    pub color: Rgba,
    /// Line thickness.
    pub thickness: Px,
    /// Vertical offset from the baseline, positive downward.
    pub offset: Px,
    /// Horizontal start, relative to the run origin.
    pub start: Px,
    /// Horizontal length.
    pub length: Px,
}

/// A run of glyphs in one font, size, and colour.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct GlyphRunItem {
    /// The node this item was built from.
    pub node: NodeId,
    /// The font, held in the resource table.
    pub font: ResourceId,
    /// Synthetic bold or skew the backend should apply on top of the face.
    pub synthesis: FontSynthesis,
    /// The variable-font axis values this run was shaped with, in the axis's user units. Empty
    /// for a static font or a run at the default instance. A backend that cannot set axes can use
    /// the `wght` entry as the weight to ask for.
    pub variations: Arc<[FontVariation]>,
    /// Font size.
    pub size: Px,
    /// Baseline origin of the run.
    pub origin: Point,
    /// The glyphs, positioned relative to `origin`.
    pub glyphs: Vec<PositionedGlyph>,
    /// Text colour.
    pub color: Rgba,
    /// Decorations drawn with the run.
    pub decorations: Vec<TextDecoration>,
    /// Text shadows, first listed is painted last (CSS order). The list is shared between the
    /// runs of one element, so cloning a run does not copy it.
    pub shadows: Arc<[TextShadow]>,
}
