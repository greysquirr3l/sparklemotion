//! 2D and 3D transforms for stacking contexts.

use super::geometry::{Point, Px, nearly};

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

    /// What the matrix does to the z = 0 plane, where CSS content lies: a 3x3 homography,
    /// row-major, taking `(x, y, 1)` to `(X, Y, W)`, with the point at `(X / W, Y / W)`.
    ///
    /// ```
    /// use ohmy::domain::transform::{Affine2, Matrix3d};
    ///
    /// let h = Matrix3d::from_affine(Affine2::translate(5.0, 7.0)).plane();
    /// assert_eq!(h, [[1.0, 0.0, 5.0], [0.0, 1.0, 7.0], [0.0, 0.0, 1.0]]);
    /// ```
    #[must_use]
    pub const fn plane(&self) -> [[f32; 3]; 3] {
        let [x, y, _, t] = self.columns;
        [
            [x[0], y[0], t[0]],
            [x[1], y[1], t[1]],
            [x[3], y[3], t[3]],
        ]
    }

    /// Where a point of the z = 0 plane lands on screen. `None` when it lands at or behind the
    /// viewer (w not above zero), where CSS draws nothing.
    ///
    /// ```
    /// use ohmy::domain::geometry::{Point, Px};
    /// use ohmy::domain::transform::Matrix3d;
    ///
    /// // perspective(100px): w = 1 - z / 100, so z = 0 stays put.
    /// let mut m = Matrix3d::IDENTITY;
    /// m.columns[2][3] = -0.01;
    /// let p = Point::new(Px(3.0), Px(4.0));
    /// assert_eq!(m.project(p), Some(p));
    /// ```
    #[must_use]
    pub fn project(&self, point: Point) -> Option<Point> {
        let (x, y) = (point.x.get(), point.y.get());
        let row = |[sx, sy, t]: [f32; 3]| sx.mul_add(x, sy.mul_add(y, t));
        let [across, down, depth] = self.plane();
        let w = row(depth);
        if !(w > f32::EPSILON && w.is_finite()) {
            return None;
        }
        let (px, py) = (row(across) / w, row(down) / w);
        (px.is_finite() && py.is_finite()).then(|| Point::new(Px(px), Px(py)))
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
