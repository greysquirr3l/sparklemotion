//! 3D transforms with perspective, which tiny-skia's 2D affine pipeline cannot draw.
//!
//! The context's content is drawn flat, in its own coordinates, into a layer of its own. The
//! layer is then resampled into the device: for each device pixel the inverse of the plane's
//! homography finds the point of the flat content that lands there, and a bilinear tap reads
//! it. Points the forward transform would put at or behind the viewer draw nothing, as in CSS.

use tiny_skia::{Pixmap, Point as SkPoint, Transform};

use crate::domain::geometry::{Point, Px, Rect};
use crate::domain::transform::Matrix3d;

/// The largest flat layer, in pixels: the rasteriser's own budget.
const MAX_FLAT_PIXELS: f32 = 4096.0 * 4096.0;

/// How a perspective context's flat layer maps into the device.
#[derive(Debug, Clone)]
pub(super) struct Projection {
    /// Device pixels to document space: the inverse of the transform outside the context.
    device_to_document: Transform,
    /// The inverse of the plane's homography, row-major.
    inverse: [[f32; 3]; 3],
    /// The bottom row of the forward homography, whose sign says if a point is in front.
    forward_w: [f32; 3],
    /// The flat layer's corner in the context's coordinates, and its pixels per unit.
    origin: (f32, f32),
    density: f32,
    /// The flat layer's size.
    pub(super) width: u32,
    pub(super) height: u32,
    /// The device pixels the projected content can cover: left, top, right, bottom.
    reach: [u32; 4],
}

impl Projection {
    /// The projection of `bounds` (the context's content) through `matrix`, inside the
    /// transform `outer` and a device canvas of `canvas` pixels. `None` when a corner lands
    /// behind the viewer, a matrix does not invert, or the flat layer would be too large.
    pub(super) fn new(
        matrix: &Matrix3d,
        outer: Transform,
        bounds: Rect,
        canvas: (u32, u32),
    ) -> Option<Self> {
        let (bx, by) = (bounds.origin.x.get(), bounds.origin.y.get());
        let (bw, bh) = (bounds.size.width.get(), bounds.size.height.get());
        if !(bw > 0.0 && bh > 0.0) {
            return None;
        }
        let corners = [(bx, by), (bx + bw, by), (bx + bw, by + bh), (bx, by + bh)]
            .map(|(x, y)| matrix.project(Point::new(Px(x), Px(y))));
        let [Some(a), Some(b), Some(c), Some(d)] = corners else {
            return None;
        };
        let mut device = [a, b, c, d].map(|p| SkPoint::from_xy(p.x.get(), p.y.get()));
        outer.map_points(&mut device);
        // Draw the flat content as finely as its most stretched edge will be shown, so the
        // resample never magnifies; never coarser than one pixel per CSS pixel.
        let length = |p: SkPoint, q: SkPoint| (p.x - q.x).hypot(p.y - q.y);
        let [p0, p1, p2, p3] = device;
        let stretch = [
            length(p0, p1) / bw,
            length(p3, p2) / bw,
            length(p0, p3) / bh,
            length(p1, p2) / bh,
        ]
        .into_iter()
        .fold(1.0_f32, f32::max);
        let density = stretch.min((MAX_FLAT_PIXELS / (bw * bh)).sqrt());
        let width = whole((bw * density).ceil())?;
        let height = whole((bh * density).ceil())?;
        let plane = matrix.plane();
        let inverse = invert(plane)?;
        let device_to_document = outer.invert()?;
        let xs = device.map(|p| p.x);
        let ys = device.map(|p| p.y);
        let lo = |v: [f32; 4]| v.into_iter().fold(f32::INFINITY, f32::min).floor();
        let hi = |v: [f32; 4]| v.into_iter().fold(f32::NEG_INFINITY, f32::max).ceil();
        let clamp = |v: f32, max: u32| whole(v.max(0.0)).unwrap_or(0).min(max);
        let reach = [
            clamp(lo(xs), canvas.0),
            clamp(lo(ys), canvas.1),
            clamp(hi(xs), canvas.0),
            clamp(hi(ys), canvas.1),
        ];
        Some(Self {
            device_to_document,
            inverse,
            forward_w: plane[2],
            origin: (bx, by),
            density,
            width,
            height,
            reach,
        })
    }

    /// Maps the context's coordinates to the flat layer's pixels.
    pub(super) fn flat(&self) -> Transform {
        Transform::from_scale(self.density, self.density)
            .pre_translate(-self.origin.0, -self.origin.1)
    }

    /// The flat layer resampled into a device pixmap of `canvas` pixels.
    pub(super) fn resample(&self, flat: &Pixmap, canvas: (u32, u32)) -> Option<Pixmap> {
        let mut out = Pixmap::new(canvas.0, canvas.1)?;
        let [left, top, right, bottom] = self.reach;
        let stride = usize::try_from(canvas.0).ok()?;
        let data = out.data_mut();
        for y in top..bottom {
            for x in left..right {
                let Some(px) = self.sample(flat, x, y) else {
                    continue;
                };
                let at = (usize::try_from(y).ok()? * stride + usize::try_from(x).ok()?) * 4;
                if let Some(slot) = data.get_mut(at..at + 4) {
                    slot.copy_from_slice(&px);
                }
            }
        }
        Some(out)
    }

    /// The premultiplied colour landing on the centre of device pixel `(x, y)`.
    fn sample(&self, flat: &Pixmap, column: u32, line: u32) -> Option<[u8; 4]> {
        let mut centre = [SkPoint::from_xy(f32_of(column)? + 0.5, f32_of(line)? + 0.5)];
        self.device_to_document.map_points(&mut centre);
        let [SkPoint { x: doc_x, y: doc_y }] = centre;
        let at = |row: [f32; 3], px: f32, py: f32| row[0].mul_add(px, row[1].mul_add(py, row[2]));
        let [across, down, depth] = self.inverse;
        let depth = at(depth, doc_x, doc_y);
        if depth.abs() <= f32::EPSILON {
            return None;
        }
        let local_x = at(across, doc_x, doc_y) / depth;
        let local_y = at(down, doc_x, doc_y) / depth;
        // The inverse also finds points on the far side of the horizon; only those the
        // forward transform puts in front of the viewer are drawn.
        if at(self.forward_w, local_x, local_y) <= f32::EPSILON {
            return None;
        }
        let flat_x = (local_x - self.origin.0).mul_add(self.density, -0.5);
        let flat_y = (local_y - self.origin.1).mul_add(self.density, -0.5);
        bilinear(flat, flat_x, flat_y)
    }
}

/// A bilinear read of a premultiplied pixmap at `(u, v)` in pixel units, pixel centres at
/// whole numbers; transparent outside it.
fn bilinear(flat: &Pixmap, u: f32, v: f32) -> Option<[u8; 4]> {
    let limit = f32_of(flat.width().max(flat.height()))? + 2.0;
    if !(u.is_finite() && v.is_finite()) || u < -1.0 || v < -1.0 || u > limit || v > limit {
        return None;
    }
    let (fu, fv) = (u.floor(), v.floor());
    let (tx, ty) = (u - fu, v - fv);
    let (x0, y0) = (signed(fu)?, signed(fv)?);
    let tap = |x: i64, y: i64| -> [f32; 4] {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
            return [0.0; 4];
        };
        flat.pixel(x, y).map_or([0.0; 4], |c| {
            [c.red(), c.green(), c.blue(), c.alpha()].map(f32::from)
        })
    };
    let lerp = |a: [f32; 4], b: [f32; 4], t: f32| {
        let mut out = [0.0; 4];
        for ((o, x), y) in out.iter_mut().zip(a).zip(b) {
            *o = (y - x).mul_add(t, x);
        }
        out
    };
    let top = lerp(tap(x0, y0), tap(x0 + 1, y0), tx);
    let bottom = lerp(tap(x0, y0 + 1), tap(x0 + 1, y0 + 1), tx);
    let c = lerp(top, bottom, ty);
    if c[3] <= 0.0 {
        return None;
    }
    Some(c.map(byte))
}

/// The inverse of a 3x3 matrix, by its adjugate. `None` when it is singular.
#[expect(
    clippy::many_single_char_names,
    reason = "the entries as the cofactor formula names them"
)]
fn invert(m: [[f32; 3]; 3]) -> Option<[[f32; 3]; 3]> {
    let [[a, b, c], [d, e, f], [g, h, i]] = m;
    let co = [
        [
            e.mul_add(i, -(f * h)),
            c.mul_add(h, -(b * i)),
            b.mul_add(f, -(c * e)),
        ],
        [
            f.mul_add(g, -(d * i)),
            a.mul_add(i, -(c * g)),
            c.mul_add(d, -(a * f)),
        ],
        [
            d.mul_add(h, -(e * g)),
            b.mul_add(g, -(a * h)),
            a.mul_add(e, -(b * d)),
        ],
    ];
    let det = a.mul_add(co[0][0], b.mul_add(co[1][0], c * co[2][0]));
    if !(det.abs() > f32::EPSILON && det.is_finite()) {
        return None;
    }
    Some(co.map(|row| row.map(|v| v / det)))
}

/// A whole number of pixels from 1 to 65536, or `None`.
fn whole(v: f32) -> Option<u32> {
    if !(v.is_finite() && (0.0..=65_536.0).contains(&v)) {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "range checked just above"
    )]
    let n = v as u32;
    (n >= 1).then_some(n)
}

/// A pixel index as a float. `None` past 2^24, where f32 stops being exact; rasters are capped
/// far below that.
fn f32_of(v: u32) -> Option<f32> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "checked to be below 2^24, which f32 holds exactly"
    )]
    (v < 1 << 24).then_some(v as f32)
}

/// A floored coordinate as an integer; coordinates are checked to be near the pixmap first.
fn signed(v: f32) -> Option<i64> {
    if !(v.is_finite() && v.abs() < 1.0e6) {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "magnitude checked just above"
    )]
    let n = v as i64;
    Some(n)
}

/// A channel in 0..=255, rounded.
const fn byte(v: f32) -> u8 {
    let v = v.round().clamp(0.0, 255.0);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255"
    )]
    let b = v as u8;
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_matrix_times_its_inverse_is_the_identity() {
        let m = [[2.0, 0.5, 3.0], [0.1, 1.5, -2.0], [0.001, 0.002, 1.0]];
        let Some(inv) = invert(m) else {
            panic!("invertible");
        };
        for (r, row) in m.iter().enumerate() {
            for c in 0..3 {
                let v: f32 = row
                    .iter()
                    .zip(&inv)
                    .map(|(x, inv_row)| x * inv_row[c])
                    .sum();
                let want = if r == c { 1.0 } else { 0.0 };
                assert!((v - want).abs() < 1e-4, "({r}, {c}) = {v}");
            }
        }
        assert!(invert([[1.0, 2.0, 3.0], [2.0, 4.0, 6.0], [0.0, 0.0, 1.0]]).is_none());
    }

    #[test]
    fn content_behind_the_viewer_is_refused() {
        // w = 1 - x / 10: the right half of a 20 px box is behind the viewer.
        let mut m = Matrix3d::IDENTITY;
        m.columns[0][3] = -0.1;
        let bounds = Rect::from_xywh(0.0, 0.0, 20.0, 20.0);
        assert!(Projection::new(&m, Transform::identity(), bounds, (100, 100)).is_none());
    }
}
