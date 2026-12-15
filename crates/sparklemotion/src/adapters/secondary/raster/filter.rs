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
            Filter::Blur(_)
            | Filter::DropShadow {
                offset_x: _,
                offset_y: _,
                blur: _,
                color: _,
            } => return None,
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
    let pixels = layer.data().len() / 4;
    blur_in_bands(layer, sigma, threads_for(pixels));
}

/// [`blur`] cut into `bands` bands of rows, run on rayon's pool; any count gives the same bytes.
fn blur_in_bands(layer: &mut Pixmap, sigma: f32, bands: usize) {
    let Some(boxes) = boxes(sigma) else {
        return;
    };
    let width = layer.width() as usize;
    let stride = width * 4;
    if stride == 0 {
        return;
    }
    let data = layer.data_mut();
    let height = data.len() / stride;
    // Every pass writes the whole of its output, so the scratch buffer's old contents never
    // show; it is kept between blurs on this thread rather than allocated and zeroed each time.
    let mut scratch = SCRATCH.take();
    scratch.resize(data.len(), 0);
    blur_passes(data, &mut scratch, stride, height, boxes, bands);
    if scratch.len() <= MAX_KEPT_SCRATCH {
        SCRATCH.set(scratch);
    }
}

/// The largest scratch buffer kept for the next blur: a 2048 x 2048 layer. A bigger one is
/// freed, so one huge blur does not hold its memory for the life of the thread.
const MAX_KEPT_SCRATCH: usize = 2048 * 2048 * 4;

thread_local! {
    static SCRATCH: std::cell::Cell<Vec<u8>> = const { std::cell::Cell::new(Vec::new()) };
}

/// The six box passes of [`blur_in_bands`], between `data` and `scratch` of the same size.
fn blur_passes(
    data: &mut [u8],
    scratch: &mut [u8],
    stride: usize,
    height: usize,
    boxes: [(usize, usize); 3],
    bands: usize,
) {
    use rayon::prelude::*;

    // A band is whole rows, so it is a plain chunk of the buffer and the bands share nothing
    // they write.
    let band_rows = height.div_ceil(bands.max(1)).max(1);
    let band = band_rows * stride;
    // Six passes between the layer and the scratch buffer, an even number, so the result ends
    // in the layer. The three along the rows run back to back in each band (layer, scratch,
    // layer, scratch); each pass down the columns needs every row of the pass before it.
    data.par_chunks_mut(band)
        .zip(scratch.par_chunks_mut(band))
        .for_each(|(rows, spare)| {
            for (pass, (d, left)) in boxes.into_iter().enumerate() {
                let (src, dst): (&[u8], &mut [u8]) = if pass.is_multiple_of(2) {
                    (&*rows, &mut *spare)
                } else {
                    (&*spare, &mut *rows)
                };
                for (from, to) in src.chunks_exact(stride).zip(dst.chunks_exact_mut(stride)) {
                    box_line(from, to, d, left);
                }
            }
        });
    for (pass, (d, left)) in boxes.into_iter().enumerate() {
        let (src, dst): (&[u8], &mut [u8]) = if pass.is_multiple_of(2) {
            (&*scratch, &mut *data)
        } else {
            (&*data, &mut *scratch)
        };
        let rows: Vec<&[u8]> = src.chunks_exact(stride).collect();
        dst.par_chunks_mut(band)
            .enumerate()
            .for_each(|(i, out)| box_columns(&rows, out, i * band_rows, d, left));
    }
}

/// How many bands a blur of `pixels` pixels is cut into. A small layer stays whole: handing it
/// to the pool costs more than it saves. Each band of a column pass sums the rows above it
/// again, so there are no more bands than threads.
fn threads_for(pixels: usize) -> usize {
    static CORES: std::sync::LazyLock<usize> = std::sync::LazyLock::new(rayon::current_num_threads);
    if pixels < 64 * 1024 {
        1
    } else {
        (*CORES).clamp(1, 8)
    }
}

/// A mean of bytes as a byte. A mean of bytes is at most 255; the `min` only makes that plain
/// to the compiler, which then needs no branch.
const fn byte_of(mean: u64) -> u8 {
    #[expect(clippy::cast_possible_truncation, reason = "at most 255 after the min")]
    let byte = if mean < 255 { mean } else { 255 } as u8;
    byte
}

/// Divides a box's sum by its width, rounded, with a multiply and a shift in place of the
/// division, which is most of a blur's arithmetic.
///
/// `multiplier` is `ceil(2^48 / width)`, too big by `e = multiplier * width - 2^48 < width`. For
/// a numerator `n` the product overshoots `n / width` by `n * e / 2^48`, which stays below
/// `1 / width` (so the floor is unchanged) while `n * e * width < 2^48`. A sum of bytes keeps
/// `n < 256 * width`, so that holds for widths up to 10 321; wider boxes divide.
#[derive(Debug, Clone, Copy)]
struct Divider {
    width: u32,
    multiplier: Option<u64>,
}

impl Divider {
    const SHIFT: u32 = 48;

    fn new(width: u32) -> Self {
        let width = width.max(1);
        let multiplier =
            (width <= 10_321).then(|| (1u64 << Self::SHIFT).div_ceil(u64::from(width)));
        Self { width, multiplier }
    }

    /// The rounded mean of every sum in `sums`, into `out`. The divider's mode is chosen once,
    /// outside the loop, so the loop is a multiply and a shift per byte.
    fn means(self, sums: &[u32], out: &mut [u8]) {
        let half = self.width / 2;
        match self.multiplier {
            Some(m) => {
                for (slot, sum) in out.iter_mut().zip(sums) {
                    *slot = byte_of((u64::from(*sum + half) * m) >> Self::SHIFT);
                }
            }
            None => {
                for (slot, sum) in out.iter_mut().zip(sums) {
                    *slot = byte_of(u64::from((*sum + half) / self.width));
                }
            }
        }
    }

    /// The rounded mean of each channel's sum.
    fn mean(self, sum: [u32; 4]) -> [u8; 4] {
        let mut out = [0; 4];
        self.means(&sum, &mut out);
        out
    }
}

/// Adds (`add`) or takes away a line of pixels from running per-pixel sums.
fn accumulate(sums: &mut [[u32; 4]], line: &[u8], add: bool) {
    for (sum, px) in sums.iter_mut().zip(line.as_chunks::<4>().0) {
        for (total, value) in sum.iter_mut().zip(px) {
            if add {
                *total += u32::from(*value);
            } else {
                *total -= u32::from(*value);
            }
        }
    }
}

/// One box blur along a line of RGBA pixels into `out`, the same length: output pixel `x` is
/// the mean of pixels `x - left .. x - left + width`, pixels past either end counting as
/// transparent. A running sum makes the box width cost nothing.
fn box_line(src: &[u8], out: &mut [u8], width: usize, left: usize) {
    let pixels = src.as_chunks::<4>().0;
    let divisor = Divider::new(u32::try_from(width).unwrap_or(u32::MAX));
    let mut sum = [0u32; 4];
    for px in pixels.iter().take(width.saturating_sub(left)) {
        accumulate(std::slice::from_mut(&mut sum), px, true);
    }
    for (x, slot) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *slot = divisor.mean(sum);
        if let Some(entering) = pixels.get(x + width - left) {
            accumulate(std::slice::from_mut(&mut sum), entering, true);
        }
        if let Some(leaving) = x.checked_sub(left).and_then(|i| pixels.get(i)) {
            accumulate(std::slice::from_mut(&mut sum), leaving, false);
        }
    }
}

/// [`box_line`] down every column at once: a running sum per column, moved one row at a time,
/// so each step reads and writes whole rows in memory order rather than striding down a
/// column.
///
/// `out` is a band of whole output rows starting at row `first`; the sums start from the input
/// rows the first output row's box covers, so a band gives the same bytes as the whole layer.
fn box_columns(rows: &[&[u8]], out: &mut [u8], first: usize, width: usize, left: usize) {
    let Some(stride) = rows.first().map(|r| r.len()) else {
        return;
    };
    let divisor = Divider::new(u32::try_from(width).unwrap_or(u32::MAX));
    // One sum per channel of every pixel in a row, flat, so each step below is a straight loop
    // over bytes with no branch inside, which the compiler vectorises.
    let mut sums = vec![0u32; stride];
    let start = first.saturating_sub(left);
    for row in rows
        .iter()
        .take((first + width).saturating_sub(left))
        .skip(start)
    {
        for (sum, value) in sums.iter_mut().zip(*row) {
            *sum += u32::from(*value);
        }
    }
    for (y, target) in (first..).zip(out.chunks_exact_mut(stride)) {
        divisor.means(&sums, target);
        let entering = rows.get(y + width - left);
        let leaving = y.checked_sub(left).and_then(|i| rows.get(i));
        match (entering, leaving) {
            (Some(entering), Some(leaving)) => {
                for ((sum, e), l) in sums.iter_mut().zip(*entering).zip(*leaving) {
                    *sum = *sum + u32::from(*e) - u32::from(*l);
                }
            }
            (Some(entering), None) => {
                for (sum, e) in sums.iter_mut().zip(*entering) {
                    *sum += u32::from(*e);
                }
            }
            (None, Some(leaving)) => {
                for (sum, l) in sums.iter_mut().zip(*leaving) {
                    *sum -= u32::from(*l);
                }
            }
            (None, None) => {}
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
        let mut out = vec![0u8; src.len()];
        box_line(&src, &mut out, 3, 1);
        let alphas: Vec<u8> = out.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
        assert_eq!(alphas, vec![0, 0, 0, 85, 85, 85, 0, 0, 0, 0]);
    }

    /// The blur as first written: prefix sums per line, columns gathered one at a time.
    fn reference_blur(data: &mut [u8], width: usize, height: usize, sigma: f32) {
        fn line_blur(src: &[u8], width: usize, left: usize) -> Vec<u8> {
            let pixels = src.as_chunks::<4>().0;
            let count = pixels.len();
            let mut prefix = vec![[0u32; 4]];
            let mut sum = [0u32; 4];
            for px in pixels {
                for (t, v) in sum.iter_mut().zip(px) {
                    *t += u32::from(*v);
                }
                prefix.push(sum);
            }
            let before = |i: isize| prefix[usize::try_from(i).unwrap_or(0).min(count)];
            let (span, left) = (
                isize::try_from(width).unwrap(),
                isize::try_from(left).unwrap(),
            );
            let divisor = u32::try_from(width).unwrap();
            let mut out = Vec::new();
            for x in 0..isize::try_from(count).unwrap() {
                let (lo, hi) = (before(x - left), before(x - left + span));
                for (h, l) in hi.into_iter().zip(lo) {
                    out.push(u8::try_from((h - l + divisor / 2) / divisor).unwrap());
                }
            }
            out
        }
        let boxes = boxes(sigma).unwrap();
        for y in 0..height {
            let mut line = data[y * width * 4..(y + 1) * width * 4].to_vec();
            for (d, left) in boxes {
                line = line_blur(&line, d, left);
            }
            data[y * width * 4..(y + 1) * width * 4].copy_from_slice(&line);
        }
        for x in 0..width {
            let mut line: Vec<u8> = (0..height)
                .flat_map(|y| data[(y * width + x) * 4..(y * width + x) * 4 + 4].to_vec())
                .collect();
            for (d, left) in boxes {
                line = line_blur(&line, d, left);
            }
            for y in 0..height {
                data[(y * width + x) * 4..(y * width + x) * 4 + 4]
                    .copy_from_slice(&line[y * 4..y * 4 + 4]);
            }
        }
    }

    #[test]
    fn the_blur_matches_the_first_implementation_byte_for_byte() {
        // Odd and even boxes, boxes wider than the layer, and premultiplied noise.
        for (width, height, sigma) in [(37, 23, 2.0), (64, 48, 5.5), (20, 90, 16.0), (5, 3, 9.0)] {
            let mut layer = Pixmap::new(width, height).unwrap();
            let mut seed = 0x2545_f491_u32;
            for px in layer.data_mut().as_chunks_mut::<4>().0 {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let [r, g, b, a] = seed.to_le_bytes();
                *px = [r.min(a), g.min(a), b.min(a), a];
            }
            let mut expected = layer.data().to_vec();
            reference_blur(&mut expected, width as usize, height as usize, sigma);
            // One band, and bands that split the rows unevenly, some shorter than a box.
            for threads in [1, 3, 7] {
                let mut banded = layer.clone();
                blur_in_bands(&mut banded, sigma, threads);
                assert!(
                    banded.data() == expected.as_slice(),
                    "{width}x{height} at {sigma} on {threads} threads"
                );
            }
        }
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
