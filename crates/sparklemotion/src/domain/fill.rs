//! Fills: solid colours and gradients.

use std::sync::Arc;

use super::color::{ColorSpace, Rgba};
use super::geometry::{Point, RoundedRect, Size};
use super::ids::NodeId;

/// Failure to build a gradient from untrusted stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FillError {
    /// A gradient needs at least two stops (one stop is a solid colour).
    #[error("a gradient needs at least two color stops")]
    TooFewStops,
    /// A stop offset was NaN or infinite.
    #[error("a color stop offset is not finite")]
    NonFiniteOffset,
    /// Stop offsets went backwards; the builder must fix them up first.
    #[error("color stop offsets must not decrease")]
    UnorderedOffsets,
}

/// One colour at a position along the gradient line, 0 at the start and 1 at the end.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ColorStop {
    /// Position along the gradient line.
    pub offset: f32,
    /// Colour at that position.
    pub color: Rgba,
}

/// At least two stops with finite, non-decreasing offsets. The list is shared, so cloning a
/// gradient (one per tile of a background layer) does not copy the stops.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "Vec<ColorStop>", into = "Vec<ColorStop>")
)]
pub struct ColorStops(Arc<[ColorStop]>);

impl ColorStops {
    /// Parses a stop list.
    ///
    /// # Errors
    ///
    /// Returns a [`FillError`] when there are fewer than two stops, an offset is not finite,
    /// or offsets decrease.
    pub fn new(stops: Vec<ColorStop>) -> Result<Self, FillError> {
        if stops.len() < 2 {
            return Err(FillError::TooFewStops);
        }
        if stops.iter().any(|s| !s.offset.is_finite()) {
            return Err(FillError::NonFiniteOffset);
        }
        if stops.windows(2).any(|w| match w {
            [a, b] => b.offset < a.offset,
            _ => false,
        }) {
            return Err(FillError::UnorderedOffsets);
        }
        Ok(Self(stops.into()))
    }

    /// The stops in order.
    #[must_use]
    pub fn as_slice(&self) -> &[ColorStop] {
        &self.0
    }

    /// The number of stops, always at least two.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Always false; a stop list holds at least two stops.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl TryFrom<Vec<ColorStop>> for ColorStops {
    type Error = FillError;
    fn try_from(stops: Vec<ColorStop>) -> Result<Self, Self::Error> {
        Self::new(stops)
    }
}

impl From<ColorStops> for Vec<ColorStop> {
    fn from(stops: ColorStops) -> Self {
        stops.0.to_vec()
    }
}

/// Whether the gradient repeats past its last stop (`repeating-*-gradient`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Repeat {
    /// Colours before the first and after the last stop extend.
    Clamp,
    /// The stop range tiles along the gradient line.
    Repeating,
}

/// A linear gradient across the item's box.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LinearGradient {
    /// CSS angle in degrees: 0 points up, 90 points right.
    pub angle_degrees: f32,
    /// The colour stops.
    pub stops: ColorStops,
    /// Space in which stops are interpolated.
    pub space: ColorSpace,
    /// Whether the gradient tiles.
    pub repeat: Repeat,
}

/// A radial gradient, an ellipse centred inside the item's box.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RadialGradient {
    /// Centre, relative to the top-left of the box.
    pub center: Point,
    /// Ending-shape radii; equal values give a circle.
    pub radii: Size,
    /// The colour stops.
    pub stops: ColorStops,
    /// Space in which stops are interpolated.
    pub space: ColorSpace,
    /// Whether the gradient tiles.
    pub repeat: Repeat,
}

/// A conic gradient sweeping around a centre.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ConicGradient {
    /// Centre, relative to the top-left of the box.
    pub center: Point,
    /// Angle where the sweep starts, in degrees, 0 pointing up.
    pub from_degrees: f32,
    /// The colour stops, offset 0 to 1 around the full turn.
    pub stops: ColorStops,
    /// Space in which stops are interpolated.
    pub space: ColorSpace,
    /// Whether the gradient tiles.
    pub repeat: Repeat,
}

/// What a shape is filled with.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Fill {
    /// A single colour.
    Solid(Rgba),
    /// A linear gradient.
    Linear(LinearGradient),
    /// A radial gradient.
    Radial(RadialGradient),
    /// A conic gradient.
    Conic(ConicGradient),
}

impl Fill {
    /// A fully transparent solid fill.
    pub const TRANSPARENT: Self = Self::Solid(Rgba::TRANSPARENT);

    /// A two-stop linear gradient in sRGB, the shape GPUI can paint natively.
    #[must_use]
    pub fn two_stop_linear(angle_degrees: f32, from: Rgba, to: Rgba) -> Self {
        Self::Linear(LinearGradient {
            angle_degrees,
            stops: ColorStops(Arc::from([
                ColorStop {
                    offset: 0.0,
                    color: from,
                },
                ColorStop {
                    offset: 1.0,
                    color: to,
                },
            ])),
            space: ColorSpace::Srgb,
            repeat: Repeat::Clamp,
        })
    }
}

/// A display item that fills a rounded rectangle (a CSS background layer).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FillItem {
    /// The node this item was built from.
    pub node: NodeId,
    /// The area to fill.
    pub shape: RoundedRect,
    /// What to fill it with.
    pub fill: Fill,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stop(offset: f32) -> ColorStop {
        ColorStop {
            offset,
            color: Rgba::BLACK,
        }
    }

    #[test]
    fn stops_reject_bad_input() {
        assert_eq!(
            ColorStops::new(vec![stop(0.0)]),
            Err(FillError::TooFewStops)
        );
        assert_eq!(
            ColorStops::new(vec![stop(0.0), stop(f32::NAN)]),
            Err(FillError::NonFiniteOffset)
        );
        assert_eq!(
            ColorStops::new(vec![stop(0.5), stop(0.2)]),
            Err(FillError::UnorderedOffsets)
        );
    }

    #[test]
    fn stops_accept_equal_offsets_for_hard_edges() {
        let stops = ColorStops::new(vec![stop(0.0), stop(0.5), stop(0.5), stop(1.0)]);
        assert_eq!(stops.map(|s| s.len()), Ok(4));
    }

    #[test]
    fn two_stop_helper_builds_a_valid_gradient() {
        let fill = Fill::two_stop_linear(90.0, Rgba::BLACK, Rgba::TRANSPARENT);
        assert!(matches!(fill, Fill::Linear(ref g) if g.stops.len() == 2));
    }
}
