//! CSS `filter` functions on a premultiplied layer.
//!
//! The colour functions are defined on straight colour (Filter Effects 1, 13.2), so each run
//! of them demultiplies a pixel once, applies every matrix in turn with the clamp the spec
//! puts after each primitive, and premultiplies once. They work on sRGB-encoded values: the
//! shorthand functions are what Chrome draws in sRGB, whatever `color-interpolation-filters`
//! says for the SVG primitives they are written as.
//!
//! `blur()` is the three box blurs the spec allows in place of a true gaussian (15.20,
//! feGaussianBlur), run on premultiplied channels so colour does not bleed out of transparent
//! pixels.

use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

use super::shader;
use crate::domain::color::Rgba;
use crate::domain::stacking::Filter;

/// How the filter's own coordinate space maps to device pixels: a rotation and a uniform
/// scale, possibly mirrored. Anything else stretches a round blur, which this does not draw.
#[derive(Debug, Clone, Copy)]
pub(super) struct Similarity {
    /// Device pixels per filter-space pixel.
    pub(super) scale: f32,
    /// The linear part, for turning a shadow's offset.
    transform: Transform,
}

impl Similarity {
    /// `None` when `transform` skews or scales unevenly.
    pub(super) fn of(transform: Transform) -> Option<Self> {
        let (a, b, c, d) = (transform.sx, transform.ky, transform.kx, transform.sy);
        let det = a.mul_add(d, -(b * c));
        let size = det.abs().sqrt();
        if !(size.is_finite() && size > 0.0) {
            return None;
        }
        let near = |x: f32, y: f32| (x - y).abs() <= size * 1e-3;
        let rotation = near(a, d) && near(b, -c);
        let mirrored = near(a, -d) && near(b, c);
        (rotation || mirrored).then_some(Self {
            scale: size,
            transform: Transform::from_row(a, b, c, d, 0.0, 0.0),
        })
    }
}

/// Applies `filters` in order to `layer`. `None` when a step could not allocate.
pub(super) fn apply(layer: &mut Pixmap, filters: &[Filter], space: Similarity) -> Option<()> {
    let mut run: Vec<Matrix> = Vec::new();
    for filter in filters {
        if let Some(matrix) = Matrix::of(filter) {
            run.push(matrix);
            continue;
        }
        recolor(layer, &run);
        run.clear();
        match *filter {
            Filter::Blur(sigma) => blur(layer, sigma.get() * space.scale),
            Filter::DropShadow {
                offset_x,
                offset_y,
                blur: radius,
                color,
            } => {
                let mut offset = [tiny_skia::Point::from_xy(offset_x.get(), offset_y.get())];
                space.transform.map_points(&mut offset);
                let [offset] = offset;
                let sigma = drop_shadow_sigma(radius.get()) * space.scale;
                drop_shadow(layer, offset, sigma, color)?;
            }
            Filter::Brightness(_)
            | Filter::Contrast(_)
            | Filter::Grayscale(_)
            | Filter::HueRotate(_)
            | Filter::Invert(_)
            | Filter::Opacity(_)
            | Filter::Saturate(_)
            | Filter::Sepia(_) => {}
        }
    }
    recolor(layer, &run);
    Some(())
}

/// The standard deviation of a `drop-shadow()` blur. Filter Effects 1 writes the function as
/// an feGaussianBlur whose `stdDeviation` is the blur length, and `region::filter_outset`
/// measures it the same way. Chrome agrees: `chrome/effects/filters-blur.html` in the
/// conformance harness matches its falloff within one level (unlike `box-shadow`, whose blur
/// is twice the deviation).
const fn drop_shadow_sigma(blur: f32) -> f32 {
    blur
}

/// A 4x5 colour matrix on straight RGBA in 0..1: one row per output channel, columns r, g, b,
/// a and a constant.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Matrix([[f32; 5]; 4]);

impl Matrix {
    /// The matrix for a colour function; `None` for blur and drop-shadow.
    fn of(filter: &Filter) -> Option<Self> {
        let unit = |v: f32| v.clamp(0.0, 1.0);
        Some(match *filter {
            Filter::Brightness(k) => Self::rgb_linear(k.max(0.0), 0.0),
            Filter::Contrast(k) => {
                let k = k.max(0.0);
                Self::rgb_linear(k, 0.5f32.mul_add(-k, 0.5))
            }
            Filter::Invert(k) => {
                let k = unit(k);
                Self::rgb_linear(2.0f32.mul_add(-k, 1.0), k)
            }
            Filter::Opacity(k) => {
                let mut m = Self::IDENTITY;
                if let Some(row) = m.0.get_mut(3) {
                    *row = [0.0, 0.0, 0.0, unit(k), 0.0];
                }
                m
            }
            Filter::Grayscale(k) => {
                let g = 1.0 - unit(k);
                Self::rgb([
                    [
                        0.7874f32.mul_add(g, 0.2126),
                        0.7152f32.mul_add(-g, 0.7152),
                        0.0722f32.mul_add(-g, 0.0722),
                    ],
                    [
                        0.2126f32.mul_add(-g, 0.2126),
                        0.2848f32.mul_add(g, 0.7152),
                        0.0722f32.mul_add(-g, 0.0722),
                    ],
                    [
                        0.2126f32.mul_add(-g, 0.2126),
                        0.7152f32.mul_add(-g, 0.7152),
                        0.9278f32.mul_add(g, 0.0722),
                    ],
                ])
            }
            Filter::Sepia(k) => Self::sepia(1.0 - unit(k)),
            Filter::Saturate(s) => {
                let s = s.max(0.0);
                Self::rgb([
                    [
                        0.787f32.mul_add(s, 0.213),
                        0.715f32.mul_add(-s, 0.715),
                        0.072f32.mul_add(-s, 0.072),
                    ],
                    [
                        0.213f32.mul_add(-s, 0.213),
                        0.285f32.mul_add(s, 0.715),
                        0.072f32.mul_add(-s, 0.072),
                    ],
                    [
                        0.213f32.mul_add(-s, 0.213),
                        0.715f32.mul_add(-s, 0.715),
                        0.928f32.mul_add(s, 0.072),
                    ],
                ])
            }
            Filter::HueRotate(degrees) => Self::hue_rotate(degrees),
            Filter::Blur(_) | Filter::DropShadow { .. } => return None,
        })
    }

    /// `sepia()` with `g` the part of the original colour kept.
    fn sepia(g: f32) -> Self {
        Self::rgb([
            [
                0.607f32.mul_add(g, 0.393),
                0.769f32.mul_add(-g, 0.769),
                0.189f32.mul_add(-g, 0.189),
            ],
            [
                0.349f32.mul_add(-g, 0.349),
                0.314f32.mul_add(g, 0.686),
                0.168f32.mul_add(-g, 0.168),
            ],
            [
                0.272f32.mul_add(-g, 0.272),
                0.534f32.mul_add(-g, 0.534),
                0.869f32.mul_add(g, 0.131),
            ],
        ])
    }

    /// `hue-rotate()` by `degrees`.
    fn hue_rotate(degrees: f32) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let at = |base: f32, c: f32, s: f32| s.mul_add(sin, c.mul_add(cos, base));
        Self::rgb([
            [
                at(0.213, 0.787, -0.213),
                at(0.715, -0.715, -0.715),
                at(0.072, -0.072, 0.928),
            ],
            [
                at(0.213, -0.213, 0.143),
                at(0.715, 0.285, 0.140),
                at(0.072, -0.072, -0.283),
            ],
            [
                at(0.213, -0.213, -0.787),
                at(0.715, -0.715, 0.715),
                at(0.072, 0.928, 0.072),
            ],
        ])
    }

    const IDENTITY: Self = Self([
        [1.0, 0.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 0.0, 1.0, 0.0],
    ]);

    /// `c * slope + intercept` on each colour channel; alpha untouched.
    const fn rgb_linear(slope: f32, intercept: f32) -> Self {
        Self([
            [slope, 0.0, 0.0, 0.0, intercept],
            [0.0, slope, 0.0, 0.0, intercept],
            [0.0, 0.0, slope, 0.0, intercept],
            [0.0, 0.0, 0.0, 1.0, 0.0],
        ])
    }

    /// A 3x3 mix of the colour channels; alpha untouched.
    const fn rgb(m: [[f32; 3]; 3]) -> Self {
        let [r, g, b] = m;
        Self([
            [r[0], r[1], r[2], 0.0, 0.0],
            [g[0], g[1], g[2], 0.0, 0.0],
            [b[0], b[1], b[2], 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.0, 0.0],
        ])
    }

    fn apply(&self, c: [f32; 4]) -> [f32; 4] {
        self.0.map(|[r, g, b, a, k]| {
            let v = r.mul_add(c[0], g.mul_add(c[1], b.mul_add(c[2], a.mul_add(c[3], k))));
            v.clamp(0.0, 1.0)
        })
    }
}

/// Runs `matrices` over every pixel: demultiply, apply each in turn, premultiply.
fn recolor(layer: &mut Pixmap, matrices: &[Matrix]) {
    if matrices.is_empty() {
        return;
    }
    for px in layer.data_mut().as_chunks_mut::<4>().0 {
        let [r, g, b, a] = px.map(f32::from);
        // Nothing here raises alpha from zero, so a transparent pixel stays transparent.
        if a <= 0.0 {
            continue;
        }
        let straight = [r / a, g / a, b / a, a / 255.0];
        let [r, g, b, a] = matrices.iter().fold(straight, |c, m| m.apply(c));
        let alpha = a * 255.0;
        *px = [r * alpha, g * alpha, b * alpha, alpha].map(byte);
    }
}

/// A channel value in 0..=255, rounded.
const fn byte(value: f32) -> u8 {
    let v = value.round().clamp(0.0, 255.0);
    // Clamped to the byte range just above.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255"
    )]
    let b = v as u8;
    b
}

/// The three boxes for a gaussian of deviation `sigma` device pixels, as `(width, left)`: each
/// box covers `left` pixels before the output pixel and `width - left - 1` after it.
fn boxes(sigma: f32) -> Option<[(usize, usize); 3]> {
    // d = floor(s * 3 * sqrt(2 pi) / 4 + 0.5), from feGaussianBlur.
    let d = (sigma * 3.0 * (2.0 * std::f32::consts::PI).sqrt() / 4.0 + 0.5).floor();
    if !(d.is_finite() && d >= 1.0) {
        return None;
    }
    // Wider than any raster the painter allows; a bigger box changes nothing.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 1..=65536"
    )]
    let d = d.min(65_536.0) as usize;
    let half = d / 2;
    Some(if d % 2 == 1 {
        [(d, half); 3]
    } else {
        // Even boxes centre on the boundary left of the pixel, then the one right of it, and a
        // third box one wider is centred, so the result does not shift.
        [(d, half), (d, half - 1), (d + 1, half)]
    })
}

/// Blurs a premultiplied layer by a gaussian of deviation `sigma` device pixels, treating
/// everything outside it as transparent.
pub(super) fn blur(layer: &mut Pixmap, sigma: f32) {
    let Some(boxes) = boxes(sigma) else {
        return;
    };
    let (width, height) = (layer.width() as usize, layer.height() as usize);
    let data = layer.data_mut();
    let mut line = Vec::new();
    let mut scratch = Vec::new();
    for y in 0..height {
        let Some(row) = data.get_mut(y * width * 4..(y + 1) * width * 4) else {
            continue;
        };
        line.clear();
        line.extend_from_slice(row);
        for (d, left) in boxes {
            box_line(&line, &mut scratch, d, left);
            std::mem::swap(&mut line, &mut scratch);
        }
        row.copy_from_slice(&line);
    }
    for x in 0..width {
        line.clear();
        for y in 0..height {
            let at = (y * width + x) * 4;
            line.extend_from_slice(data.get(at..at + 4).unwrap_or(&[0; 4]));
        }
        for (d, left) in boxes {
            box_line(&line, &mut scratch, d, left);
            std::mem::swap(&mut line, &mut scratch);
        }
        for (y, px) in line.as_chunks::<4>().0.iter().enumerate() {
            let at = (y * width + x) * 4;
            if let Some(slot) = data.get_mut(at..at + 4) {
                slot.copy_from_slice(px);
            }
        }
    }
}

/// One box blur along a line of RGBA pixels, from prefix sums so the box width costs nothing.
fn box_line(src: &[u8], out: &mut Vec<u8>, width: usize, left: usize) {
    let pixels = src.as_chunks::<4>().0;
    let count = pixels.len();
    // prefix[i] is the sum of the first i pixels, per channel.
    let mut prefix = Vec::with_capacity(count + 1);
    let mut sum = [0u32; 4];
    prefix.push(sum);
    for px in pixels {
        for (total, value) in sum.iter_mut().zip(px) {
            *total += u32::from(*value);
        }
        prefix.push(sum);
    }
    let before = |i: isize| -> [u32; 4] {
        let i = usize::try_from(i).unwrap_or(0).min(count);
        prefix.get(i).copied().unwrap_or([0; 4])
    };
    let span = isize::try_from(width).unwrap_or(isize::MAX);
    let left = isize::try_from(left).unwrap_or(0);
    let divisor = u32::try_from(width).unwrap_or(u32::MAX);
    out.clear();
    for x in 0..isize::try_from(count).unwrap_or(0) {
        let (start, end) = (before(x - left), before(x - left + span));
        for (hi, lo) in end.into_iter().zip(start) {
            let mean = (hi - lo + divisor / 2) / divisor;
            out.push(u8::try_from(mean).unwrap_or(u8::MAX));
        }
    }
}

/// Draws a blurred, coloured copy of the layer's alpha under it, moved by `offset` device
/// pixels.
fn drop_shadow(
    layer: &mut Pixmap,
    offset: tiny_skia::Point,
    sigma: f32,
    color: Rgba,
) -> Option<()> {
    let tint = shader::color(color).premultiply();
    let tint = [tint.red(), tint.green(), tint.blue(), tint.alpha()];
    let mut shadow = Pixmap::new(layer.width(), layer.height())?;
    let source = layer.data().as_chunks::<4>().0;
    for (out, src) in shadow
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(source)
    {
        let alpha = f32::from(src[3]);
        *out = tint.map(|t| byte(t * alpha));
    }
    blur(&mut shadow, sigma);
    let mut merged = Pixmap::new(layer.width(), layer.height())?;
    let moved = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..PixmapPaint::default()
    };
    let shift = Transform::from_translate(offset.x, offset.y);
    merged.draw_pixmap(0, 0, shadow.as_ref(), &moved, shift, None);
    merged.draw_pixmap(
        0,
        0,
        layer.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    *layer = merged;
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grayscale_keeps_luminance_and_sepia_tints() {
        let Some(grey) = Matrix::of(&Filter::Grayscale(1.0)) else {
            panic!("a colour matrix");
        };
        let [r, g, b, a] = grey.apply([1.0, 0.0, 0.0, 1.0]);
        assert!((r - 0.2126).abs() < 1e-4 && (g - r).abs() < 1e-4 && (b - r).abs() < 1e-4);
        assert!((a - 1.0).abs() < f32::EPSILON);
        let none = Matrix::of(&Filter::Sepia(0.0)).map(|m| m.apply([0.3, 0.6, 0.9, 1.0]));
        let Some([r, g, b, _]) = none else {
            panic!("a colour matrix");
        };
        assert!((r - 0.3).abs() < 1e-4 && (g - 0.6).abs() < 1e-4 && (b - 0.9).abs() < 1e-4);
    }

    #[test]
    fn a_full_turn_of_hue_changes_nothing() {
        let Some(turn) = Matrix::of(&Filter::HueRotate(360.0)) else {
            panic!("a colour matrix");
        };
        let [r, g, b, _] = turn.apply([0.8, 0.4, 0.1, 1.0]);
        assert!((r - 0.8).abs() < 1e-3 && (g - 0.4).abs() < 1e-3 && (b - 0.1).abs() < 1e-3);
    }

    #[test]
    fn the_boxes_follow_the_spec_for_odd_and_even_widths() {
        // sigma 2 gives d = floor(2 * 1.88 + 0.5) = 4: two offset boxes and one wider.
        assert_eq!(boxes(2.0), Some([(4, 2), (4, 1), (5, 2)]));
        // sigma 1 gives d = 2.
        assert_eq!(boxes(1.0), Some([(2, 1), (2, 0), (3, 1)]));
        assert_eq!(boxes(1.5).map(|b| b[0].0), Some(3));
        assert_eq!(boxes(0.1), None);
        assert_eq!(boxes(f32::NAN), None);
    }

    #[test]
    fn a_box_blur_keeps_the_total() {
        let mut src = vec![0u8; 40];
        if let Some(px) = src.get_mut(16..20) {
            px.copy_from_slice(&[255, 0, 0, 255]);
        }
        let mut out = Vec::new();
        box_line(&src, &mut out, 3, 1);
        let alphas: Vec<u8> = out.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
        assert_eq!(alphas, vec![0, 0, 0, 85, 85, 85, 0, 0, 0, 0]);
    }

    #[test]
    fn a_similarity_is_a_rotation_and_a_uniform_scale() {
        let turned = Transform::from_rotate(30.0).post_scale(2.0, 2.0);
        let Some(space) = Similarity::of(turned) else {
            panic!("a similarity");
        };
        assert!((space.scale - 2.0).abs() < 1e-4);
        assert!(Similarity::of(Transform::from_scale(-1.0, 1.0)).is_some());
        assert!(Similarity::of(Transform::from_scale(2.0, 1.0)).is_none());
        assert!(Similarity::of(Transform::from_row(1.0, 0.0, 0.5, 1.0, 0.0, 0.0)).is_none());
        assert!(Similarity::of(Transform::from_scale(0.0, 0.0)).is_none());
    }
}
