//! Image resources as premultiplied tiny-skia pixmaps.
//!
//! The painter decodes into GPUI's BGRA frames, which this adapter cannot use, so the decode is
//! repeated here in the layout tiny-skia draws from.

use tiny_skia::{IntSize, Pixmap};

use crate::domain::resources::{ImageData, ImageFormat};

/// The image as premultiplied RGBA, with the file's orientation applied. `None` when it does
/// not decode.
pub(super) fn pixmap(data: &ImageData) -> Option<Pixmap> {
    let rgba = match data {
        ImageData::Rgba8 {
            width,
            height,
            pixels,
        } => image::RgbaImage::from_raw(*width, *height, pixels.to_vec())?,
        ImageData::Encoded { format, bytes } => {
            use image::ImageDecoder as _;
            let reader =
                image::ImageReader::with_format(std::io::Cursor::new(bytes.as_ref()), map(*format));
            let mut decoder = reader.into_decoder().ok()?;
            let orientation = decoder.orientation().ok()?;
            let mut picture = image::DynamicImage::from_decoder(decoder).ok()?;
            picture.apply_orientation(orientation);
            picture.into_rgba8()
        }
    };
    let size = IntSize::from_wh(rgba.width(), rgba.height())?;
    let mut bytes = rgba.into_raw();
    for px in bytes.as_chunks_mut::<4>().0 {
        let alpha = u16::from(px[3]);
        for channel in &mut px[..3] {
            // (c * a + 127) / 255, rounded, never above 255.
            let scaled = (u16::from(*channel) * alpha + 127) / 255;
            *channel = u8::try_from(scaled).unwrap_or(u8::MAX);
        }
    }
    Pixmap::from_vec(bytes, size)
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

    #[test]
    fn straight_pixels_are_premultiplied() {
        let Ok(data) = ImageData::rgba8(2, 1, vec![255, 0, 0, 255, 200, 100, 50, 128].into())
        else {
            panic!("valid pixels");
        };
        let Some(pixmap) = pixmap(&data) else {
            panic!("decodes");
        };
        assert_eq!(pixmap.data(), &[255, 0, 0, 255, 100, 50, 25, 128]);
    }

    #[test]
    fn junk_bytes_do_not_decode() {
        let Ok(junk) = ImageData::encoded(ImageFormat::Png, vec![1_u8, 2, 3].into()) else {
            panic!("wrapped");
        };
        assert!(pixmap(&junk).is_none());
    }
}
