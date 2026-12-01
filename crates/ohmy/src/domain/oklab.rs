//! Oklab conversion, after Bjorn Ottosson's reference implementation.
//!
//! The functions work on linear sRGB triples. The display list builder (T08) reuses them for
//! `oklab()`, `oklch()`, and `color-mix()`; this module only converts.

#![expect(
    clippy::suboptimal_flops,
    clippy::many_single_char_names,
    reason = "the matrices are written as in the published reference, one term per channel"
)]

/// A colour in the Oklab perceptual space.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Oklab {
    /// Perceived lightness, 0 for black to 1 for white.
    pub l: f32,
    /// Green (negative) to red (positive) axis.
    pub a: f32,
    /// Blue (negative) to yellow (positive) axis.
    pub b: f32,
}

impl Oklab {
    /// Builds an Oklab colour.
    #[must_use]
    pub const fn new(l: f32, a: f32, b: f32) -> Self {
        Self { l, a, b }
    }

    /// Converts linear sRGB (components nominally 0 to 1) to Oklab.
    #[must_use]
    pub fn from_linear_srgb([r, g, b]: [f32; 3]) -> Self {
        let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        Self {
            l: 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
            a: 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
            b: 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
        }
    }

    /// Converts to linear sRGB. The result may fall outside 0 to 1 for out-of-gamut colours.
    #[must_use]
    pub fn to_linear_srgb(self) -> [f32; 3] {
        let l = (self.l + 0.396_337_78 * self.a + 0.215_803_76 * self.b).powi(3);
        let m = (self.l - 0.105_561_346 * self.a - 0.063_854_17 * self.b).powi(3);
        let s = (self.l - 0.089_484_18 * self.a - 1.291_485_5 * self.b).powi(3);
        [
            4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
            -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
            -0.004_196_086 * l - 0.703_418_6 * m + 1.707_614_7 * s,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOLERANCE: f32 = 1e-4;

    fn assert_oklab(actual: Oklab, l: f32, a: f32, b: f32) {
        assert!(
            (actual.l - l).abs() < TOLERANCE
                && (actual.a - a).abs() < TOLERANCE
                && (actual.b - b).abs() < TOLERANCE,
            "got {actual:?}, want ({l}, {a}, {b})"
        );
    }

    #[test]
    fn matches_reference_primaries() {
        // Reference values from Ottosson's Oklab post, linear sRGB inputs.
        assert_oklab(Oklab::from_linear_srgb([1.0, 1.0, 1.0]), 1.0, 0.0, 0.0);
        assert_oklab(Oklab::from_linear_srgb([0.0, 0.0, 0.0]), 0.0, 0.0, 0.0);
        assert_oklab(
            Oklab::from_linear_srgb([1.0, 0.0, 0.0]),
            0.627_955,
            0.224_863,
            0.125_846,
        );
        assert_oklab(
            Oklab::from_linear_srgb([0.0, 1.0, 0.0]),
            0.866_440,
            -0.233_888,
            0.179_498,
        );
        assert_oklab(
            Oklab::from_linear_srgb([0.0, 0.0, 1.0]),
            0.452_014,
            -0.032_457,
            -0.311_528,
        );
    }

    #[test]
    fn round_trips_through_linear_srgb() {
        for rgb in [[0.2, 0.5, 0.8], [0.9, 0.1, 0.3], [0.0, 0.0, 0.0], [1.0; 3]] {
            let back = Oklab::from_linear_srgb(rgb).to_linear_srgb();
            for (x, y) in rgb.iter().zip(back) {
                assert!((x - y).abs() < TOLERANCE, "{rgb:?} -> {back:?}");
            }
        }
    }
}
