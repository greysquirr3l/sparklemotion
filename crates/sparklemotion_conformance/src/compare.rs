//! Fuzzy image comparison and diff images.

use image::{Rgba, RgbaImage};

/// How far a rendering may stray from its reference and still pass.
///
/// At most `max_difference` on any channel, on at most `max_pixels` pixels: the same two
/// numbers as WPT's `<meta name=fuzzy content="maxDifference=..;totalPixels=..">`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tolerance {
    /// The largest channel difference allowed, 0 to 255.
    pub max_difference: u8,
    /// How many pixels may differ at all.
    pub max_pixels: usize,
}

impl Tolerance {
    /// Identical images only.
    pub const EXACT: Self = Self {
        max_difference: 0,
        max_pixels: 0,
    };

    /// Parses WPT's fuzzy syntax: `maxDifference=0-3;totalPixels=0-100`, or the short form
    /// `0-3;0-100`. A range keeps its upper end; a lone number is both ends. A prefix naming a
    /// reference (`ref.html:maxDifference=..`) is ignored.
    ///
    /// ```
    /// use sparklemotion_conformance::compare::Tolerance;
    ///
    /// let t = Tolerance::parse("maxDifference=0-3;totalPixels=0-100").expect("valid");
    /// assert_eq!((t.max_difference, t.max_pixels), (3, 100));
    /// assert_eq!(Tolerance::parse("2;40").map(|t| t.max_pixels), Some(40));
    /// assert_eq!(Tolerance::parse("nonsense"), None);
    /// ```
    #[must_use]
    pub fn parse(content: &str) -> Option<Self> {
        let content = content
            .rsplit_once(':')
            .map_or(content, |(_, rest)| rest)
            .trim();
        let mut parts = content.split(';').map(str::trim);
        let (first, second) = (parts.next()?, parts.next()?);
        let value = |part: &str, key: &str| {
            let range = part.strip_prefix(key).map_or(part, |rest| {
                rest.trim_start().strip_prefix('=').unwrap_or(rest).trim()
            });
            let upper = range.rsplit_once('-').map_or(range, |(_, high)| high);
            upper.trim().parse::<usize>().ok()
        };
        let max_difference = u8::try_from(value(first, "maxDifference")?).ok()?;
        let max_pixels = value(second, "totalPixels")?;
        Some(Self {
            max_difference,
            max_pixels,
        })
    }

    /// The looser of two tolerances, channel and pixel count each.
    #[must_use]
    pub fn max(self, other: Self) -> Self {
        Self {
            max_difference: self.max_difference.max(other.max_difference),
            max_pixels: self.max_pixels.max(other.max_pixels),
        }
    }
}

/// How two images differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Difference {
    /// Pixels with any channel difference.
    pub pixels: usize,
    /// The largest channel difference seen.
    pub max_difference: u8,
}

impl Difference {
    /// True when the difference is within `tolerance`.
    #[must_use]
    pub const fn within(self, tolerance: Tolerance) -> bool {
        let few_enough = self.pixels <= tolerance.max_pixels;
        let small_enough = self.max_difference <= tolerance.max_difference;
        few_enough && small_enough
    }
}

/// Two images of different sizes cannot be compared pixel by pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizeMismatch {
    /// The rendering's width and height.
    pub actual: (u32, u32),
    /// The reference's width and height.
    pub expected: (u32, u32),
}

impl std::fmt::Display for SizeMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "rendered {}x{}, reference is {}x{}",
            self.actual.0, self.actual.1, self.expected.0, self.expected.1
        )
    }
}

impl std::error::Error for SizeMismatch {}

/// The largest channel difference between two pixels. Alpha counts like a colour channel.
fn channel_difference(a: Rgba<u8>, b: Rgba<u8>) -> u8 {
    a.0.iter()
        .zip(b.0)
        .map(|(x, y)| x.abs_diff(y))
        .max()
        .unwrap_or(0)
}

/// The channel difference up to which pixels from two different renderers count as the same.
///
/// Skia in Chrome and Metal in Sparklemotion round 8-bit blending differently, by 1 or 2 across whole
/// areas, which says nothing about the CSS.
pub const RENDERER_NOISE: u8 = 2;

/// Compares `actual` with `expected`, counting a pixel only when some channel differs by more
/// than `floor` (0 for images from the same renderer, [`RENDERER_NOISE`] for Chrome's).
///
/// # Errors
///
/// Returns [`SizeMismatch`] when the images differ in size.
///
/// ```
/// use image::{Rgba, RgbaImage};
/// use sparklemotion_conformance::compare::{Tolerance, compare};
///
/// let white = RgbaImage::from_pixel(4, 4, Rgba([255; 4]));
/// let mut off = white.clone();
/// off.put_pixel(1, 1, Rgba([250, 255, 255, 255]));
/// off.put_pixel(2, 2, Rgba([254, 255, 255, 255]));
/// let difference = compare(&off, &white, 0).expect("same size");
/// assert_eq!((difference.pixels, difference.max_difference), (2, 5));
/// assert!(!difference.within(Tolerance::EXACT));
/// assert_eq!(compare(&off, &white, 2).map(|d| d.pixels), Ok(1));
/// ```
pub fn compare(
    actual: &RgbaImage,
    expected: &RgbaImage,
    floor: u8,
) -> Result<Difference, SizeMismatch> {
    if actual.dimensions() != expected.dimensions() {
        return Err(SizeMismatch {
            actual: actual.dimensions(),
            expected: expected.dimensions(),
        });
    }
    let mut difference = Difference {
        pixels: 0,
        max_difference: 0,
    };
    for (a, b) in actual.pixels().zip(expected.pixels()) {
        let d = channel_difference(*a, *b);
        if d > floor {
            difference.pixels += 1;
            difference.max_difference = difference.max_difference.max(d);
        }
    }
    Ok(difference)
}

/// Compares `actual` with `expected`, leaving out the bottom `skipped` rows of both.
///
/// The rows Chrome's ghost band covers are not part of the page, so they are not compared; the
/// rows above them are. Skipping nothing compares the whole picture.
///
/// # Errors
///
/// Returns [`SizeMismatch`] when the images differ in size.
///
/// ```
/// use image::{Rgba, RgbaImage};
/// use sparklemotion_conformance::compare::compare_above;
///
/// let white = RgbaImage::from_pixel(4, 4, Rgba([255; 4]));
/// let mut off = white.clone();
/// off.put_pixel(0, 3, Rgba([0, 0, 0, 255]));
/// assert_eq!(compare_above(&off, &white, 0, 1).map(|d| d.pixels), Ok(0));
/// assert_eq!(compare_above(&off, &white, 0, 0).map(|d| d.pixels), Ok(1));
/// ```
pub fn compare_above(
    actual: &RgbaImage,
    expected: &RgbaImage,
    floor: u8,
    skipped: u32,
) -> Result<Difference, SizeMismatch> {
    if actual.dimensions() != expected.dimensions() {
        return Err(SizeMismatch {
            actual: actual.dimensions(),
            expected: expected.dimensions(),
        });
    }
    let mut difference = Difference {
        pixels: 0,
        max_difference: 0,
    };
    let mut left = actual.height();
    for (got, want) in actual.rows().zip(expected.rows()) {
        if left <= skipped {
            break;
        }
        left -= 1;
        for (a, b) in got.zip(want) {
            let d = channel_difference(*a, *b);
            if d > floor {
                difference.pixels += 1;
                difference.max_difference = difference.max_difference.max(d);
            }
        }
    }
    Ok(difference)
}

/// A picture of where two images differ: the reference faded to a light grey, with differing
/// pixels in red, brighter the larger the difference. Areas outside the smaller image are
/// marked as differing.
#[must_use]
pub fn diff_image(actual: &RgbaImage, expected: &RgbaImage) -> RgbaImage {
    diff_image_above(actual, expected, 0)
}

/// A picture of where two images differ, leaving out the bottom `skipped` rows.
///
/// The rows left out are drawn as the reference's own grey: nobody compared them, so they are
/// not marked as differing.
#[must_use]
pub fn diff_image_above(actual: &RgbaImage, expected: &RgbaImage, skipped: u32) -> RgbaImage {
    let width = actual.width().max(expected.width());
    let height = actual.height().max(expected.height());
    let bottom = height.saturating_sub(skipped);
    RgbaImage::from_fn(width, height, |x, y| {
        match (
            actual.get_pixel_checked(x, y),
            expected.get_pixel_checked(x, y),
        ) {
            (Some(got), Some(want)) => {
                if y >= bottom {
                    return faded(*want);
                }
                let difference = channel_difference(*got, *want);
                if difference == 0 {
                    faded(*want)
                } else {
                    Rgba([128_u8.saturating_add(difference / 2), 0, 0, 255])
                }
            }
            _ => Rgba([255, 0, 255, 255]),
        }
    })
}

/// A pixel faded towards white, so the red of a difference stands out.
fn faded(pixel: Rgba<u8>) -> Rgba<u8> {
    let [red, green, blue, _] = pixel.0;
    let luma = (u16::from(red) + u16::from(green) + u16::from(blue)) / 3;
    // Fade towards white so the red stands out.
    let faded = u8::try_from(192 + luma / 4).unwrap_or(u8::MAX);
    Rgba([faded, faded, faded, 255])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_parses_ranges_numbers_and_prefixes() {
        let parsed = |s| Tolerance::parse(s).map(|t| (t.max_difference, t.max_pixels));
        assert_eq!(
            parsed("maxDifference=0-3;totalPixels=0-100"),
            Some((3, 100))
        );
        assert_eq!(
            parsed("maxDifference = 5 ; totalPixels = 20"),
            Some((5, 20))
        );
        assert_eq!(parsed("ref.html:0-2;0-8"), Some((2, 8)));
        assert_eq!(
            parsed("maxDifference=0-300;totalPixels=1"),
            None,
            "a channel is a byte"
        );
        assert_eq!(parsed("3"), None);
    }

    #[test]
    fn compare_counts_pixels_and_the_largest_difference() {
        let a = RgbaImage::from_pixel(3, 2, Rgba([10, 20, 30, 255]));
        assert_eq!(
            compare(&a, &a.clone(), 0),
            Ok(Difference {
                pixels: 0,
                max_difference: 0
            })
        );
        let mut b = a.clone();
        b.put_pixel(0, 0, Rgba([10, 20, 40, 255]));
        b.put_pixel(2, 1, Rgba([12, 20, 30, 255]));
        let d = compare(&b, &a, 0).expect("same size");
        assert_eq!((d.pixels, d.max_difference), (2, 10));
        assert!(d.within(Tolerance {
            max_difference: 10,
            max_pixels: 2
        }));
        assert!(!d.within(Tolerance {
            max_difference: 9,
            max_pixels: 2
        }));
        let small = RgbaImage::new(1, 1);
        assert!(compare(&small, &a, 0).is_err());
        assert_eq!(
            compare(&b, &a, 2).map(|d| d.pixels),
            Ok(1),
            "the 2-level change is noise"
        );
    }

    #[test]
    fn compare_above_leaves_the_bottom_rows_out() {
        let a = RgbaImage::from_pixel(2, 4, Rgba([10; 4]));
        let mut b = a.clone();
        b.put_pixel(0, 3, Rgba([200; 4]));
        assert_eq!(compare_above(&b, &a, 0, 1).map(|d| d.pixels), Ok(0));
        assert_eq!(compare_above(&b, &a, 0, 0).map(|d| d.pixels), Ok(1));
        assert_eq!(compare_above(&b, &a, 0, 4).map(|d| d.pixels), Ok(0));
        assert!(compare_above(&RgbaImage::new(1, 1), &a, 0, 0).is_err());
    }

    #[test]
    fn diff_image_marks_only_differing_pixels() {
        let a = RgbaImage::from_pixel(2, 1, Rgba([255; 4]));
        let mut b = a.clone();
        b.put_pixel(1, 0, Rgba([0, 0, 0, 255]));
        let diff = diff_image(&b, &a);
        assert_eq!(diff.get_pixel(0, 0).0, [255, 255, 255, 255]);
        assert_eq!(diff.get_pixel(1, 0).0, [255, 0, 0, 255]);
        let wider = RgbaImage::from_pixel(3, 1, Rgba([255; 4]));
        assert_eq!(diff_image(&a, &wider).get_pixel(2, 0).0, [255, 0, 255, 255]);
    }
}
