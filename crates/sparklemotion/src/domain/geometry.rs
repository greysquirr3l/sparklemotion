//! Lengths, scale factors, rectangles, corner radii, and transforms.
//!
//! Display lists are expressed in CSS pixels ([`Px`]). The paint backend multiplies by a
//! [`Scale`] to get device pixels ([`DevicePx`]).

use std::ops::{Add, Div, Mul, Neg, Sub};

pub use super::transform::{Affine2, Matrix3d};

/// Failure to build a geometry value from untrusted numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GeometryError {
    /// A scale factor must be finite and greater than zero.
    #[error("scale factor must be finite and greater than zero")]
    InvalidScale,
}

/// Compares two floats with a tolerance of one machine epsilon.
pub(crate) fn nearly(a: f32, b: f32) -> bool {
    (a - b).abs() <= f32::EPSILON
}

/// A length in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Px(pub f32);

impl Px {
    /// Zero length.
    pub const ZERO: Self = Self(0.0);

    /// The raw number of CSS pixels.
    #[must_use]
    pub const fn get(self) -> f32 {
        self.0
    }

    /// True when the length is zero within one epsilon.
    #[must_use]
    pub fn is_zero(self) -> bool {
        nearly(self.0, 0.0)
    }

    /// The larger of two lengths.
    #[must_use]
    pub const fn max(self, other: Self) -> Self {
        Self(self.0.max(other.0))
    }

    /// The smaller of two lengths.
    #[must_use]
    pub const fn min(self, other: Self) -> Self {
        Self(self.0.min(other.0))
    }
}

impl Add for Px {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self(self.0 + rhs.0)
    }
}

impl Sub for Px {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self(self.0 - rhs.0)
    }
}

impl Neg for Px {
    type Output = Self;
    fn neg(self) -> Self {
        Self(-self.0)
    }
}

impl Mul<f32> for Px {
    type Output = Self;
    fn mul(self, rhs: f32) -> Self {
        Self(self.0 * rhs)
    }
}

impl Div<f32> for Px {
    type Output = Self;
    fn div(self, rhs: f32) -> Self {
        Self(self.0 / rhs)
    }
}

/// A length in physical device pixels.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DevicePx(pub f32);

impl DevicePx {
    /// The raw number of device pixels.
    #[must_use]
    pub const fn get(self) -> f32 {
        self.0
    }
}

/// The ratio of device pixels to CSS pixels. Always finite and greater than zero.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "f32", into = "f32"))]
pub struct Scale(f32);

impl Scale {
    /// One device pixel per CSS pixel.
    pub const IDENTITY: Self = Self(1.0);

    /// Parses a scale factor.
    ///
    /// # Errors
    ///
    /// Returns [`GeometryError::InvalidScale`] when the value is not finite or not positive.
    pub fn new(value: f32) -> Result<Self, GeometryError> {
        if value.is_finite() && value > 0.0 {
            Ok(Self(value))
        } else {
            Err(GeometryError::InvalidScale)
        }
    }

    /// The factor as a number.
    #[must_use]
    pub const fn get(self) -> f32 {
        self.0
    }

    /// Converts CSS pixels to device pixels.
    #[must_use]
    pub fn to_device(self, px: Px) -> DevicePx {
        DevicePx(px.0 * self.0)
    }

    /// Converts device pixels to CSS pixels.
    #[must_use]
    pub fn to_css(self, device: DevicePx) -> Px {
        Px(device.0 / self.0)
    }
}

impl TryFrom<f32> for Scale {
    type Error = GeometryError;
    fn try_from(value: f32) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<Scale> for f32 {
    fn from(scale: Scale) -> Self {
        scale.0
    }
}

/// A point in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Point {
    /// Horizontal position.
    pub x: Px,
    /// Vertical position.
    pub y: Px,
}

impl Point {
    /// Builds a point from two lengths.
    #[must_use]
    pub const fn new(x: Px, y: Px) -> Self {
        Self { x, y }
    }
}

/// A size in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Size {
    /// Horizontal extent.
    pub width: Px,
    /// Vertical extent.
    pub height: Px,
}

impl Size {
    /// Builds a size from two lengths.
    #[must_use]
    pub const fn new(width: Px, height: Px) -> Self {
        Self { width, height }
    }
}

/// An axis-aligned rectangle in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Rect {
    /// Top-left corner.
    pub origin: Point,
    /// Extent.
    pub size: Size,
}

impl Rect {
    /// Builds a rectangle from its origin and size.
    #[must_use]
    pub const fn new(origin: Point, size: Size) -> Self {
        Self { origin, size }
    }

    /// Builds a rectangle from plain numbers: x, y, width, height.
    #[must_use]
    pub const fn from_xywh(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self::new(Point::new(Px(x), Px(y)), Size::new(Px(width), Px(height)))
    }

    /// The x coordinate of the right edge.
    #[must_use]
    pub fn right(self) -> Px {
        self.origin.x + self.size.width
    }

    /// The y coordinate of the bottom edge.
    #[must_use]
    pub fn bottom(self) -> Px {
        self.origin.y + self.size.height
    }

    /// True when the rectangle covers no area.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.size.width.0 <= 0.0 || self.size.height.0 <= 0.0
    }

    /// True when the point lies inside the rectangle (left and top edges inclusive).
    #[must_use]
    pub fn contains(self, point: Point) -> bool {
        point.x >= self.origin.x
            && point.x < self.right()
            && point.y >= self.origin.y
            && point.y < self.bottom()
    }

    /// The overlap of two rectangles, or `None` when they do not overlap.
    #[must_use]
    pub fn intersect(self, other: Self) -> Option<Self> {
        let left = self.origin.x.max(other.origin.x);
        let top = self.origin.y.max(other.origin.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        if right > left && bottom > top {
            Some(Self::new(
                Point::new(left, top),
                Size::new(right - left, bottom - top),
            ))
        } else {
            None
        }
    }
}

/// An elliptical corner radius. Equal axes give a circular corner.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Radius {
    /// Horizontal radius.
    pub x: Px,
    /// Vertical radius.
    pub y: Px,
}

impl Radius {
    /// A square corner.
    pub const ZERO: Self = Self {
        x: Px::ZERO,
        y: Px::ZERO,
    };

    /// A circular corner.
    #[must_use]
    pub const fn circular(r: Px) -> Self {
        Self { x: r, y: r }
    }

    /// True when both axes are zero.
    #[must_use]
    pub fn is_zero(self) -> bool {
        self.x.is_zero() && self.y.is_zero()
    }

    /// True when the corner is square or circular.
    #[must_use]
    pub fn is_circular(self) -> bool {
        nearly(self.x.0, self.y.0)
    }
}

/// The four corner radii of a rounded rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CornerRadii {
    /// Top-left corner.
    pub top_left: Radius,
    /// Top-right corner.
    pub top_right: Radius,
    /// Bottom-right corner.
    pub bottom_right: Radius,
    /// Bottom-left corner.
    pub bottom_left: Radius,
}

impl CornerRadii {
    /// All corners square.
    pub const ZERO: Self = Self::uniform(Radius::ZERO);

    /// The same radius on every corner.
    #[must_use]
    pub const fn uniform(radius: Radius) -> Self {
        Self {
            top_left: radius,
            top_right: radius,
            bottom_right: radius,
            bottom_left: radius,
        }
    }

    /// The corners in clockwise order from the top left.
    #[must_use]
    pub const fn all(self) -> [Radius; 4] {
        [
            self.top_left,
            self.top_right,
            self.bottom_right,
            self.bottom_left,
        ]
    }

    /// True when every corner is square.
    #[must_use]
    pub fn is_zero(self) -> bool {
        self.all().iter().all(|r| r.is_zero())
    }

    /// True when every corner is square or circular (per-corner values may differ).
    #[must_use]
    pub fn is_circular(self) -> bool {
        self.all().iter().all(|r| r.is_circular())
    }
}

/// A rectangle with per-corner radii.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RoundedRect {
    /// The bounding rectangle.
    pub rect: Rect,
    /// The corner radii.
    pub radii: CornerRadii,
}

impl RoundedRect {
    /// A rectangle with square corners.
    #[must_use]
    pub const fn square(rect: Rect) -> Self {
        Self {
            rect,
            radii: CornerRadii::ZERO,
        }
    }

    /// A rectangle with the given radii.
    #[must_use]
    pub const fn new(rect: Rect, radii: CornerRadii) -> Self {
        Self { rect, radii }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_rejects_non_positive_and_non_finite() {
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(Scale::new(bad), Err(GeometryError::InvalidScale));
        }
        assert!(Scale::new(2.0).is_ok());
    }

    #[test]
    fn scale_converts_both_ways() {
        let s = Scale::new(2.0).unwrap_or(Scale::IDENTITY);
        assert_eq!(s.to_device(Px(10.0)), DevicePx(20.0));
        assert_eq!(s.to_css(DevicePx(20.0)), Px(10.0));
        assert!((DevicePx(3.0).get() - 3.0).abs() < f32::EPSILON);
    }

    #[test]
    fn rect_intersect_and_contains() {
        let a = Rect::from_xywh(0.0, 0.0, 10.0, 10.0);
        let b = Rect::from_xywh(5.0, 5.0, 10.0, 10.0);
        assert_eq!(a.intersect(b), Some(Rect::from_xywh(5.0, 5.0, 5.0, 5.0)));
        assert_eq!(a.intersect(Rect::from_xywh(10.0, 0.0, 5.0, 5.0)), None);
        assert!(a.contains(Point::new(Px(0.0), Px(0.0))));
        assert!(!a.contains(Point::new(Px(10.0), Px(5.0))));
        assert!(Rect::from_xywh(0.0, 0.0, 0.0, 4.0).is_empty());
    }

    #[test]
    fn radii_report_circularity() {
        assert!(CornerRadii::ZERO.is_zero());
        assert!(CornerRadii::uniform(Radius::circular(Px(4.0))).is_circular());
        let mut elliptical = CornerRadii::ZERO;
        elliptical.top_left = Radius {
            x: Px(8.0),
            y: Px(4.0),
        };
        assert!(!elliptical.is_circular());
        assert!(!elliptical.is_zero());
    }
}
