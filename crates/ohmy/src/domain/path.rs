//! Vector paths, filled or stroked.

use super::fill::Fill;
use super::geometry::{Point, Px};
use super::ids::NodeId;

/// One path segment.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PathCommand {
    /// Start a new subpath.
    MoveTo(Point),
    /// A straight line to the point.
    LineTo(Point),
    /// A quadratic Bezier: control point, end point.
    QuadTo(Point, Point),
    /// A cubic Bezier: two control points, end point.
    CubicTo(Point, Point, Point),
    /// Close the current subpath.
    Close,
}

/// A sequence of path commands.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Path {
    /// The commands in drawing order.
    pub commands: Vec<PathCommand>,
}

/// How overlapping subpaths decide what is inside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum FillRule {
    /// Non-zero winding.
    NonZero,
    /// Even-odd.
    EvenOdd,
}

/// The shape of a stroke end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum LineCap {
    /// Flat at the endpoint.
    Butt,
    /// Rounded.
    Round,
    /// Flat, extended by half the width.
    Square,
}

/// The shape of a stroke corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum LineJoin {
    /// Sharp corner.
    Miter,
    /// Rounded corner.
    Round,
    /// Cut corner.
    Bevel,
}

/// Stroke parameters.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Stroke {
    /// Line width.
    pub width: Px,
    /// Paint for the line.
    pub fill: Fill,
    /// Alternating dash and gap lengths; empty means solid.
    pub dashes: Vec<Px>,
    /// Line ends.
    pub cap: LineCap,
    /// Line corners.
    pub join: LineJoin,
}

/// Whether a path is filled or stroked.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PathPaint {
    /// Fill the inside.
    Fill {
        /// Paint for the inside.
        fill: Fill,
        /// Which points are inside.
        rule: FillRule,
    },
    /// Draw the outline.
    Stroke(Stroke),
}

/// A path painted with a fill or a stroke.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PathItem {
    /// The node this item was built from.
    pub node: NodeId,
    /// The geometry.
    pub path: Path,
    /// How it is painted.
    pub paint: PathPaint,
}
