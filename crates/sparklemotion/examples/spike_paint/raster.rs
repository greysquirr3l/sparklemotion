//! The raster layer: a 512x512 CPU buffer drawn through `Window::paint_image`.
//!
//! The buffer holds moving shapes that are blurred with a box filter, which
//! is the kind of work a CSS `filter: blur()` fallback would do on the CPU.
//! `RenderImage` is immutable and gets a fresh `ImageId` from a global
//! counter, and the sprite atlas is keyed by that id. So an animated buffer
//! needs a new `RenderImage` every frame, and nothing frees the atlas tile
//! unless the caller passes the old image to `Window::drop_image`.

use std::sync::Arc;

use gpui::{Bounds, Corners, Pixels, RenderImage, Window, px};
use image::{Frame, RgbaImage};

use super::error::SpikeError;
use super::stats::FrameStats;

/// Side length of the square buffer, in device pixels.
pub(super) const SIDE: u32 = 512;
const SIDE_USIZE: usize = SIDE as usize;
const BLUR_RADIUS: isize = 9;

/// How the layer manages `RenderImage`s across frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Strategy {
    /// New image every frame, never dropped.
    Leak,
    /// New image every frame, the previous one passed to `drop_image`.
    Evict,
    /// One image built once and repainted. The content does not animate.
    Static,
}

/// CPU pixels in BGRA order, premultiplied (every pixel is opaque).
#[derive(Debug)]
pub(super) struct Canvas {
    pixels: Vec<[u8; 4]>,
    scratch: Vec<[u8; 4]>,
}

impl Canvas {
    pub(super) fn new() -> Self {
        let blank = vec![[0, 0, 0, 255]; SIDE_USIZE * SIDE_USIZE];
        Self {
            scratch: blank.clone(),
            pixels: blank,
        }
    }

    /// Draws the scene for time `t` (seconds), then blurs it in place.
    pub(super) fn render(&mut self, t: f32) {
        self.draw_shapes(t);
        self.blur();
    }

    // Only the macOS surface reads the pixels back; elsewhere the example draws nothing.
    #[cfg(target_os = "macos")]
    pub(super) fn pixels(&self) -> &[[u8; 4]] {
        &self.pixels
    }

    fn draw_shapes(&mut self, t: f32) {
        let side = SIDE as f32;
        // (orbit phase, orbit speed, radius, blue, green, red)
        let shapes: [(f32, f32, f32, u8, u8, u8); 5] = [
            (0.0, 1.1, 70.0, 60, 200, 255),
            (1.3, 0.7, 50.0, 255, 120, 80),
            (2.6, 1.7, 40.0, 90, 255, 150),
            (3.9, 0.9, 60.0, 220, 90, 255),
            (5.2, 1.4, 35.0, 255, 255, 255),
        ];
        let centers: Vec<(f32, f32, f32, [u8; 4])> = shapes
            .iter()
            .map(|&(phase, speed, radius, b, g, r)| {
                let angle = phase + t * speed;
                (
                    side * 0.5 + angle.cos() * side * 0.28,
                    side * 0.5 + (angle * 1.3).sin() * side * 0.28,
                    radius * radius,
                    [b, g, r, 255],
                )
            })
            .collect();
        for (index, pixel) in self.pixels.iter_mut().enumerate() {
            let x = (index % SIDE_USIZE) as f32;
            let y = (index / SIDE_USIZE) as f32;
            let shade = (y / side * 40.0) as u8;
            *pixel = [30 + shade, 24, 20, 255];
            for &(cx, cy, radius_sq, color) in &centers {
                let (dx, dy) = (x - cx, y - cy);
                if dx * dx + dy * dy < radius_sq {
                    *pixel = color;
                }
            }
        }
    }

    /// Separable box blur: rows, transpose, rows, transpose back.
    fn blur(&mut self) {
        blur_rows(&self.pixels, &mut self.scratch);
        transpose(&self.scratch, &mut self.pixels);
        blur_rows(&self.pixels, &mut self.scratch);
        transpose(&self.scratch, &mut self.pixels);
    }

    /// Flat BGRA bytes for `image::RgbaImage`, which `RenderImage` stores.
    pub(super) fn to_bytes(&self) -> Vec<u8> {
        self.pixels.iter().flatten().copied().collect()
    }
}

fn pixel_at(line: &[[u8; 4]], index: isize) -> [u8; 4] {
    usize::try_from(index)
        .ok()
        .and_then(|i| line.get(i))
        .copied()
        .unwrap_or([0, 0, 0, 0])
}

fn blur_rows(source: &[[u8; 4]], destination: &mut [[u8; 4]]) {
    let width = (2 * BLUR_RADIUS + 1) as u32;
    for (src_row, dst_row) in source
        .as_chunks::<SIDE_USIZE>()
        .0
        .iter()
        .zip(destination.as_chunks_mut::<SIDE_USIZE>().0.iter_mut())
    {
        let mut sums = [0_u32; 4];
        for offset in -BLUR_RADIUS..=BLUR_RADIUS {
            let p = pixel_at(src_row.as_slice(), offset);
            for (sum, channel) in sums.iter_mut().zip(p) {
                *sum += u32::from(channel);
            }
        }
        for (x, out) in dst_row.iter_mut().enumerate() {
            let x = x as isize;
            for (slot, sum) in out.iter_mut().zip(sums) {
                *slot = (sum / width) as u8;
            }
            let entering = pixel_at(src_row.as_slice(), x + BLUR_RADIUS + 1);
            let leaving = pixel_at(src_row.as_slice(), x - BLUR_RADIUS);
            for ((sum, add), sub) in sums.iter_mut().zip(entering).zip(leaving) {
                *sum = *sum + u32::from(add) - u32::from(sub);
            }
        }
    }
}

fn transpose(source: &[[u8; 4]], destination: &mut [[u8; 4]]) {
    for (x, column) in destination
        .as_chunks_mut::<SIDE_USIZE>()
        .0
        .iter_mut()
        .enumerate()
    {
        for (y, out) in column.iter_mut().enumerate() {
            *out = source.get(y * SIDE_USIZE + x).copied().unwrap_or_default();
        }
    }
}

fn build_image(bytes: Vec<u8>) -> Option<Arc<RenderImage>> {
    let buffer = RgbaImage::from_raw(SIDE, SIDE, bytes)?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(buffer)])))
}

/// Owns the canvas and the image lifecycle for one strategy.
#[derive(Debug)]
pub(super) struct RasterLayer {
    strategy: Strategy,
    canvas: Canvas,
    previous: Option<Arc<RenderImage>>,
    fixed: Option<Arc<RenderImage>>,
}

impl RasterLayer {
    pub(super) fn new(strategy: Strategy) -> Self {
        Self {
            strategy,
            canvas: Canvas::new(),
            previous: None,
            fixed: None,
        }
    }

    pub(super) const fn canvas(&self) -> &Canvas {
        &self.canvas
    }

    pub(super) const fn canvas_mut(&mut self) -> &mut Canvas {
        &mut self.canvas
    }

    /// Paints the layer into `bounds` with rounded corners.
    ///
    /// `t` is the animation clock in seconds.
    pub(super) fn paint(
        &mut self,
        window: &mut Window,
        bounds: Bounds<Pixels>,
        t: f32,
        stats: &mut FrameStats,
    ) -> gpui::Result<()> {
        let image = match self.strategy {
            Strategy::Static => {
                if let Some(image) = &self.fixed {
                    Arc::clone(image)
                } else {
                    let image = self.fresh_image(t, stats)?;
                    self.fixed = Some(Arc::clone(&image));
                    image
                }
            }
            Strategy::Leak | Strategy::Evict => self.fresh_image(t, stats)?,
        };
        window.paint_image(
            bounds,
            bounds,
            Corners::all(px(24.0)),
            Arc::clone(&image),
            0,
            false,
        )?;
        if self.strategy == Strategy::Evict {
            // The previous frame's scene has already been submitted, so its
            // tile can go. A scene that replays old sprites would skip the
            // missing texture (see MetalAtlas::metal_texture).
            if let Some(old) = self.previous.replace(image) {
                window.drop_image(old)?;
                stats.images_dropped += 1;
            }
        }
        Ok(())
    }

    fn fresh_image(&mut self, t: f32, stats: &mut FrameStats) -> gpui::Result<Arc<RenderImage>> {
        self.canvas.render(t);
        let bytes = self.canvas.to_bytes();
        stats.bytes_produced += bytes.len() as u64;
        let image =
            build_image(bytes).ok_or_else(|| SpikeError("pixel buffer size mismatch".into()))?;
        stats.images_created += 1;
        Ok(image)
    }
}
