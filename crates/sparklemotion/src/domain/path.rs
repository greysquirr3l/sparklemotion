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

impl Path {
    /// The box around every point and control point, which contains the curve. `None` for a
    /// path with no points.
    ///
    /// ```
    /// use sparklemotion::domain::geometry::{Point, Px, Rect};
    /// use sparklemotion::domain::path::{Path, PathCommand};
    ///
    /// let p = |x, y| Point::new(Px(x), Px(y));
    /// let path = Path {
    ///     commands: vec![PathCommand::MoveTo(p(1.0, 2.0)), PathCommand::LineTo(p(5.0, -1.0))],
    /// };
    /// assert_eq!(path.bounds(), Some(Rect::from_xywh(1.0, -1.0, 4.0, 3.0)));
    /// ```
    #[must_use]
    pub fn bounds(&self) -> Option<super::geometry::Rect> {
        let mut points = self.commands.iter().flat_map(|command| match command {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) => [Some(*p), None, None],
            PathCommand::QuadTo(a, b) => [Some(*a), Some(*b), None],
            PathCommand::CubicTo(a, b, c) => [Some(*a), Some(*b), Some(*c)],
            PathCommand::Close => [None, None, None],
        });
        let first = points.by_ref().flatten().next()?;
        let (mut x0, mut y0, mut x1, mut y1) =
            (first.x.get(), first.y.get(), first.x.get(), first.y.get());
        for p in points.flatten() {
            x0 = x0.min(p.x.get());
            y0 = y0.min(p.y.get());
            x1 = x1.max(p.x.get());
            y1 = y1.max(p.y.get());
        }
        Some(super::geometry::Rect::from_xywh(x0, y0, x1 - x0, y1 - y0))
    }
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
