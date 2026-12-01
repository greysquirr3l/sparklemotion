//! Lengths, scale factors, rectangles, corner radii, and transforms.
//!
//! Display lists are expressed in CSS pixels ([`Px`]). The paint backend multiplies by a
//! [`Scale`] to get device pixels ([`DevicePx`]).

use std::ops::{Add, Div, Mul, Neg, Sub};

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

/// A 2D affine transform in CSS `matrix(a, b, c, d, e, f)` order.
///
/// A point maps to `(a*x + c*y + e, b*x + d*y + f)`.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Affine2 {
    /// Matrix entry a.
    pub a: f32,
    /// Matrix entry b.
    pub b: f32,
    /// Matrix entry c.
    pub c: f32,
    /// Matrix entry d.
    pub d: f32,
    /// Horizontal translation.
    pub e: f32,
    /// Vertical translation.
    pub f: f32,
}

impl Affine2 {
    /// The transform that changes nothing.
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    /// A translation.
    #[must_use]
    pub const fn translate(x: f32, y: f32) -> Self {
        Self {
            e: x,
            f: y,
            ..Self::IDENTITY
        }
    }

    /// A scale about the origin.
    #[must_use]
    pub const fn scale(x: f32, y: f32) -> Self {
        Self {
            a: x,
            d: y,
            ..Self::IDENTITY
        }
    }

    /// A rotation about the origin, clockwise on screen, in degrees.
    #[must_use]
    pub fn rotate_degrees(degrees: f32) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Self {
            a: cos,
            b: sin,
            c: -sin,
            d: cos,
            e: 0.0,
            f: 0.0,
        }
    }

    /// True when the transform is the identity within one epsilon per entry.
    #[must_use]
    pub fn is_identity(&self) -> bool {
        self.entries()
            .iter()
            .zip(Self::IDENTITY.entries())
            .all(|(x, y)| nearly(*x, y))
    }

    /// The transform that applies `self` first and `next` second.
    #[must_use]
    #[expect(
        clippy::suboptimal_flops,
        clippy::suspicious_operation_groupings,
        reason = "a 2x3 matrix product written term by term"
    )]
    pub fn then(self, next: Self) -> Self {
        Self {
            a: next.a * self.a + next.c * self.b,
            b: next.b * self.a + next.d * self.b,
            c: next.a * self.c + next.c * self.d,
            d: next.b * self.c + next.d * self.d,
            e: next.a * self.e + next.c * self.f + next.e,
            f: next.b * self.e + next.d * self.f + next.f,
        }
    }

    /// Maps a point.
    #[must_use]
    #[expect(
        clippy::suboptimal_flops,
        reason = "a matrix-vector product written term by term"
    )]
    pub fn apply(&self, point: Point) -> Point {
        Point::new(
            Px(self.a * point.x.0 + self.c * point.y.0 + self.e),
            Px(self.b * point.x.0 + self.d * point.y.0 + self.f),
        )
    }

    const fn entries(&self) -> [f32; 6] {
        [self.a, self.b, self.c, self.d, self.e, self.f]
    }
}

impl Default for Affine2 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// A 4x4 matrix for CSS 3D transforms, stored column-major as `columns[column][row]`.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Matrix3d {
    /// The four columns, each holding four rows.
    pub columns: [[f32; 4]; 4],
}

impl Matrix3d {
    /// The matrix that changes nothing.
    pub const IDENTITY: Self = Self {
        columns: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    };

    /// Embeds a 2D transform, following the CSS `matrix3d` mapping.
    #[must_use]
    pub const fn from_affine(t: Affine2) -> Self {
        Self {
            columns: [
                [t.a, t.b, 0.0, 0.0],
                [t.c, t.d, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [t.e, t.f, 0.0, 1.0],
            ],
        }
    }

    /// True when the matrix is the identity within one epsilon per entry.
    #[must_use]
    pub fn is_identity(&self) -> bool {
        self.columns
            .iter()
            .flatten()
            .zip(Self::IDENTITY.columns.iter().flatten())
            .all(|(x, y)| nearly(*x, *y))
    }

    /// The 2D transform this matrix equals, or `None` when it uses z, perspective, or
    /// shears z into x or y.
    #[must_use]
    #[expect(clippy::many_single_char_names, reason = "CSS matrix entry names")]
    pub fn as_affine(&self) -> Option<Affine2> {
        let [
            [a, b, a2, a3],
            [c, d, c2, c3],
            [z0, z1, z2, z3],
            [e, f, e2, e3],
        ] = self.columns;
        let flat = nearly(a2, 0.0)
            && nearly(a3, 0.0)
            && nearly(c2, 0.0)
            && nearly(c3, 0.0)
            && nearly(z0, 0.0)
            && nearly(z1, 0.0)
            && nearly(z2, 1.0)
            && nearly(z3, 0.0)
            && nearly(e2, 0.0)
            && nearly(e3, 1.0);
        flat.then_some(Affine2 { a, b, c, d, e, f })
    }

    /// The matrix that applies `self` first and `next` second.
    #[must_use]
    pub fn then(&self, next: &Self) -> Self {
        let mut columns = [[0.0_f32; 4]; 4];
        for (out_col, self_col) in columns.iter_mut().zip(self.columns.iter()) {
            for (row, cell) in out_col.iter_mut().enumerate() {
                *cell = self_col
                    .iter()
                    .zip(next.columns.iter())
                    .map(|(s, next_col)| s * next_col.get(row).copied().unwrap_or(0.0))
                    .sum();
            }
        }
        Self { columns }
    }
}

impl Default for Matrix3d {
    fn default() -> Self {
        Self::IDENTITY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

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

    #[test]
    fn affine_then_applies_in_order() {
        let t = Affine2::scale(2.0, 2.0).then(Affine2::translate(10.0, 0.0));
        let p = t.apply(Point::new(Px(3.0), Px(4.0)));
        assert_eq!(p, Point::new(Px(16.0), Px(8.0)));
        assert!(Affine2::IDENTITY.is_identity());
        assert!(!t.is_identity());
    }

    #[test]
    fn affine_rotation_quarter_turn() {
        let p = Affine2::rotate_degrees(90.0).apply(Point::new(Px(1.0), Px(0.0)));
        assert!(close(p.x.0, 0.0) && close(p.y.0, 1.0));
    }

    #[test]
    fn matrix3d_round_trips_affine() {
        let t = Affine2::translate(3.0, 4.0).then(Affine2::scale(2.0, 5.0));
        assert_eq!(Matrix3d::from_affine(t).as_affine(), Some(t));
        assert!(Matrix3d::IDENTITY.is_identity());
        let mut perspective = Matrix3d::IDENTITY;
        perspective.columns[2][3] = -0.01;
        assert_eq!(perspective.as_affine(), None);
    }

    #[test]
    fn matrix3d_then_matches_affine_then() {
        let a = Affine2::translate(1.0, 2.0);
        let b = Affine2::scale(3.0, 4.0);
        let m = Matrix3d::from_affine(a).then(&Matrix3d::from_affine(b));
        assert_eq!(m.as_affine(), Some(a.then(b)));
    }
}
