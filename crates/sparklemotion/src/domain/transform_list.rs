//! Transforms as CSS writes them, for animations.
//!
//! The `translate`, `rotate` and `scale` properties and a `transform` function list
//! interpolate the way CSS interpolates them,
//! value by value and function by function, so a turn from `0deg` to `360deg` spins once rather
//! than standing still as a matrix would.

use super::geometry::Point;
use super::transform::Affine2;

/// One transform function, resolved to pixels and degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TransformFn {
    /// `translate(x, y)` in pixels.
    Translate(f32, f32),
    /// `scale(x, y)`.
    Scale(f32, f32),
    /// `rotate(a)` in degrees, clockwise.
    Rotate(f32),
    /// Any other function, as its matrix.
    Matrix(Affine2),
}

impl TransformFn {
    fn affine(self) -> Affine2 {
        match self {
            Self::Translate(x, y) => Affine2::translate(x, y),
            Self::Scale(x, y) => Affine2::scale(x, y),
            Self::Rotate(degrees) => Affine2::rotate_degrees(degrees),
            Self::Matrix(m) => m,
        }
    }

    /// The same function `t` of the way to `other`, when both are the same kind.
    fn toward(self, other: Self, t: f32) -> Option<Self> {
        let lerp = |a: f32, b: f32| (b - a).mul_add(t, a);
        Some(match (self, other) {
            (Self::Translate(ax, ay), Self::Translate(bx, by)) => {
                Self::Translate(lerp(ax, bx), lerp(ay, by))
            }
            (Self::Scale(ax, ay), Self::Scale(bx, by)) => Self::Scale(lerp(ax, bx), lerp(ay, by)),
            (Self::Rotate(a), Self::Rotate(b)) => Self::Rotate(lerp(a, b)),
            _ => return None,
        })
    }
}

/// An element's whole transform as CSS composes it: `translate`, then `rotate`, then `scale`,
/// then the `transform` list, about `transform-origin`.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TransformParts {
    /// The `translate` property, in pixels.
    pub translate: (f32, f32),
    /// The `rotate` property, in degrees.
    pub rotate: f32,
    /// The `scale` property.
    pub scale: (f32, f32),
    /// The `transform` functions, first written first.
    pub list: Vec<TransformFn>,
}

impl Default for TransformParts {
    fn default() -> Self {
        Self {
            translate: (0.0, 0.0),
            rotate: 0.0,
            scale: (1.0, 1.0),
            list: Vec::new(),
        }
    }
}

impl TransformParts {
    /// The matrix about the border box's top-left corner, turning about `origin`.
    ///
    /// ```
    /// use sparklemotion::domain::geometry::{Point, Px};
    /// use sparklemotion::domain::transform_list::TransformParts;
    ///
    /// let half_turn = TransformParts { rotate: 180.0, ..TransformParts::default() };
    /// let m = half_turn.affine(Point::new(Px(5.0), Px(5.0)));
    /// let corner = m.apply(Point::default());
    /// assert!((corner.x.0 - 10.0).abs() < 1e-4 && (corner.y.0 - 10.0).abs() < 1e-4);
    /// ```
    #[must_use]
    pub fn affine(&self, origin: Point) -> Affine2 {
        // The list's last function applies to the point first; then scale, rotate, translate.
        let mut m = Affine2::IDENTITY;
        for f in self.list.iter().rev() {
            m = m.then(f.affine());
        }
        let m = m
            .then(Affine2::scale(self.scale.0, self.scale.1))
            .then(Affine2::rotate_degrees(self.rotate))
            .then(Affine2::translate(self.translate.0, self.translate.1));
        Affine2::translate(-origin.x.0, -origin.y.0)
            .then(m)
            .then(Affine2::translate(origin.x.0, origin.y.0))
    }

    /// The value `t` of the way to `other`, as CSS interpolates: each property in a straight
    /// line, and the lists function by function when they match. Lists that do not match
    /// become matrices, which the caller interpolates by decomposition: `None` then.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the display list's transforms are f32"
    )]
    pub fn toward(&self, other: &Self, t: f64) -> Option<Self> {
        let t32 = t as f32;
        let lerp = |a: f32, b: f32| (b - a).mul_add(t32, a);
        let list = if self.list.is_empty() || other.list.is_empty() {
            // `none` interpolates as the identity of the other list's functions.
            let (some, from_none) = if self.list.is_empty() {
                (&other.list, true)
            } else {
                (&self.list, false)
            };
            some.iter()
                .map(|f| {
                    let identity = match f {
                        TransformFn::Translate(..) => TransformFn::Translate(0.0, 0.0),
                        TransformFn::Scale(..) => TransformFn::Scale(1.0, 1.0),
                        TransformFn::Rotate(_) => TransformFn::Rotate(0.0),
                        TransformFn::Matrix(_) => TransformFn::Matrix(Affine2::IDENTITY),
                    };
                    let (a, b) = if from_none {
                        (identity, *f)
                    } else {
                        (*f, identity)
                    };
                    a.toward(b, t32)
                })
                .collect::<Option<Vec<_>>>()?
        } else if self.list.len() == other.list.len() {
            self.list
                .iter()
                .zip(&other.list)
                .map(|(a, b)| a.toward(*b, t32))
                .collect::<Option<Vec<_>>>()?
        } else {
            return None;
        };
        Some(Self {
            translate: (
                lerp(self.translate.0, other.translate.0),
                lerp(self.translate.1, other.translate.1),
            ),
            rotate: lerp(self.rotate, other.rotate),
            scale: (
                lerp(self.scale.0, other.scale.0),
                lerp(self.scale.1, other.scale.1),
            ),
            list,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::geometry::Px;

    #[test]
    fn a_full_turn_spins_through_its_middle() {
        let from = TransformParts::default();
        let to = TransformParts {
            list: vec![TransformFn::Rotate(360.0)],
            ..TransformParts::default()
        };
        let half = from.toward(&to, 0.5).expect("matching lists");
        assert_eq!(half.list, [TransformFn::Rotate(180.0)]);
    }

    #[test]
    fn properties_compose_translate_rotate_scale_then_the_list() {
        let parts = TransformParts {
            translate: (10.0, 0.0),
            rotate: 90.0,
            scale: (2.0, 2.0),
            list: vec![TransformFn::Translate(1.0, 0.0)],
        };
        // (0,0) -> list (1,0) -> scale (2,0) -> rotate (0,2) -> translate (10,2).
        let p = parts.affine(Point::default()).apply(Point::default());
        assert!(
            (p.x.0 - 10.0).abs() < 1e-4 && (p.y.0 - 2.0).abs() < 1e-4,
            "{p:?}"
        );
        let origin = Point::new(Px(3.0), Px(3.0));
        let still = TransformParts::default().affine(origin);
        assert!(still.is_identity());
    }

    #[test]
    fn lists_that_do_not_match_ask_for_matrices() {
        let a = TransformParts {
            list: vec![TransformFn::Rotate(10.0)],
            ..TransformParts::default()
        };
        let b = TransformParts {
            list: vec![TransformFn::Scale(2.0, 2.0)],
            ..TransformParts::default()
        };
        assert_eq!(a.toward(&b, 0.5), None);
    }
}
