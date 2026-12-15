//! Decoded images, cached across frames by the identity of their bytes.
//!
//! Resource ids are assigned per table, so id 3 in one build can be a different image in the
//! next. The engine keeps one `Arc` of an image's bytes between builds, so the address of that
//! allocation is the key; the cache holds a clone of the `Arc`, so the address cannot be reused
//! for other bytes while the entry lives.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::RenderImage;

use crate::domain::geometry::{Px, Size};
use crate::domain::resources::{ImageData, ImageFormat};

/// A decoded image ready for `paint_image`.
#[derive(Debug, Clone)]
pub(super) struct Decoded {
    /// GPUI's image, BGRA.
    pub(super) image: Arc<RenderImage>,
    /// The natural size in image pixels, which is also its size in CSS pixels.
    pub(super) natural: Size,
}

#[derive(Debug)]
struct Entry {
    // Keeps the keyed address alive.
    _bytes: Arc<[u8]>,
    decoded: Option<Decoded>,
    used: bool,
}

/// Decoded images, keyed by the identity of their bytes.
#[derive(Debug, Default)]
pub(super) struct ImageCache {
    entries: HashMap<usize, Entry>,
    decodes: u64,
}

impl ImageCache {
    /// The decoded image for `data`, decoding it on first use. `None` when the bytes cannot be
    /// decoded; the failure is cached too, so a broken image is decoded once.
    pub(super) fn get(&mut self, data: &ImageData) -> Option<Decoded> {
        let bytes = bytes_of(data);
        let key = Arc::as_ptr(bytes).cast::<u8>().addr();
        let entry = self.entries.entry(key).or_insert_with(|| {
            self.decodes = self.decodes.saturating_add(1);
            Entry {
                _bytes: Arc::clone(bytes),
                decoded: decode(data),
                used: false,
            }
        });
        entry.used = true;
        entry.decoded.clone()
    }

    /// Ends a frame: removes the images the frame did not use and returns them, so the caller
    /// can free their atlas tiles with `Window::drop_image`.
    pub(super) fn retire_unused(&mut self) -> Vec<Arc<RenderImage>> {
        let mut retired = Vec::new();
        self.entries.retain(|_, entry| {
            let keep = std::mem::replace(&mut entry.used, false);
            if !keep && let Some(decoded) = &entry.decoded {
                retired.push(Arc::clone(&decoded.image));
            }
            keep
        });
        retired
    }

    /// How many images have been decoded (or failed to) over the cache's lifetime.
    #[must_use]
    pub(super) const fn decodes(&self) -> u64 {
        self.decodes
    }

    /// How many images are cached.
    #[must_use]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// The bytes whose identity names an image.
pub(super) const fn bytes_of(data: &ImageData) -> &Arc<[u8]> {
    match data {
        ImageData::Encoded { bytes, format: _ } => bytes,
        ImageData::Rgba8 {
            pixels,
            width: _,
            height: _,
        } => pixels,
    }
}

/// Decodes image data into GPUI's BGRA layout, applying the file's orientation as GPUI's own
/// image loader does.
#[must_use]
pub(super) fn decode(data: &ImageData) -> Option<Decoded> {
    let bgra = match data {
        // Raw pixels (a raster the rasteriser drew every frame it changes) are swapped into
        // BGRA as they are copied out of the shared buffer: one pass rather than a copy and a
        // swap.
        ImageData::Rgba8 {
            width,
            height,
            pixels,
        } => {
            let swapped: Vec<u8> = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|&[r, g, b, a]| [b, g, r, a])
                .collect();
            image::RgbaImage::from_raw(*width, *height, swapped)?
        }
        ImageData::Encoded { format, bytes } => {
            use image::ImageDecoder as _;
            let reader =
                image::ImageReader::with_format(std::io::Cursor::new(bytes.as_ref()), map(*format));
            let mut decoder = reader.into_decoder().ok()?;
            let orientation = decoder.orientation().ok()?;
            let mut picture = image::DynamicImage::from_decoder(decoder).ok()?;
            picture.apply_orientation(orientation);
            let mut rgba = picture.into_rgba8();
            for pixel in rgba.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            rgba
        }
    };
    let natural = Size::new(Px(dimension(bgra.width())), Px(dimension(bgra.height())));
    let frame = image::Frame::new(bgra);
    Some(Decoded {
        image: Arc::new(RenderImage::new(vec![frame])),
        natural,
    })
}

#[expect(
    clippy::cast_precision_loss,
    reason = "image sides are bounded by the engine's pixel budget, far below 2^24"
)]
const fn dimension(pixels: u32) -> f32 {
    pixels as f32
}

const fn map(format: ImageFormat) -> image::ImageFormat {
    match format {
        ImageFormat::Png => image::ImageFormat::Png,
        ImageFormat::Jpeg => image::ImageFormat::Jpeg,
        ImageFormat::Gif => image::ImageFormat::Gif,
        ImageFormat::WebP => image::ImageFormat::WebP,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn red_pixel() -> ImageData {
        let Ok(data) = ImageData::rgba8(1, 1, vec![255, 0, 0, 128].into()) else {
            panic!("valid pixels");
        };
        data
    }

    #[test]
    fn decoding_swaps_to_bgra_and_keeps_straight_alpha() {
        let Some(decoded) = decode(&red_pixel()) else {
            panic!("decodes");
        };
        assert_eq!(decoded.natural, Size::new(Px(1.0), Px(1.0)));
        assert_eq!(decoded.image.as_bytes(0), Some(&[0_u8, 0, 255, 128][..]));
    }

    #[test]
    fn the_same_bytes_decode_once_and_unused_images_retire() {
        let mut cache = ImageCache::default();
        let data = red_pixel();
        let first = cache.get(&data).map(|d| d.image.id);
        let again = cache.get(&data.clone()).map(|d| d.image.id);
        assert_eq!(first, again);
        assert_eq!(cache.decodes(), 1);
        assert!(cache.retire_unused().is_empty(), "used this frame");
        assert_eq!(cache.retire_unused().len(), 1, "not used in the next frame");
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn undecodable_bytes_are_tried_once() {
        let mut cache = ImageCache::default();
        let Ok(junk) = ImageData::encoded(ImageFormat::Png, vec![1_u8, 2, 3].into()) else {
            panic!("non-empty");
        };
        assert!(cache.get(&junk).is_none());
        assert!(cache.get(&junk).is_none());
        assert_eq!(cache.decodes(), 1);
        assert_eq!(cache.len(), 1);
    }
}
