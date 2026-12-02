//! Computed colours to the domain colour.
//!
//! Stylo resolves `oklch()`, `oklab()`, `color-mix()`, `color(display-p3 ...)`, `currentColor`
//! and system colours to an [`AbsoluteColor`] in whatever space the author wrote. The display
//! list carries sRGB, so every colour goes to sRGB and one that lands outside the gamut is
//! mapped with the CSS Color 4 algorithm in `domain::gamut`, not clamped per channel.

use style::color::{AbsoluteColor, ColorSpace};
use style::values::computed::Color;

use crate::domain::color::Rgba;

/// A resolved colour as domain sRGB, gamut mapped when it is outside sRGB.
pub(super) fn rgba(color: &AbsoluteColor) -> Rgba {
    let [r, g, b, a] = *color.to_color_space(ColorSpace::Srgb).raw_components();
    from_srgb_components(r, g, b, a)
}

/// A computed colour (which may be `currentColor`) as domain sRGB.
pub(super) fn resolve(color: &Color, current: &AbsoluteColor) -> Rgba {
    rgba(&color.resolve_to_absolute(current))
}

/// The conversion shared with the tests: a `none` component (NaN) counts as zero.
pub(super) fn from_srgb_components(r: f32, g: f32, b: f32, a: f32) -> Rgba {
    let clean = |v: f32| if v.is_nan() { 0.0 } else { v };
    let (r, g, b) = (clean(r), clean(g), clean(b));
    let alpha = if a.is_nan() { 1.0 } else { a };
    let inside = |v: f32| (0.0..=1.0).contains(&v);
    if inside(r) && inside(g) && inside(b) {
        Rgba::srgb(r, g, b, alpha)
    } else {
        Rgba::srgb(r, g, b, alpha).gamut_mapped_srgb()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use style::color::AbsoluteColor;

    fn abs(space: ColorSpace, c: [f32; 3], alpha: f32) -> AbsoluteColor {
        AbsoluteColor::new(space, c[0], c[1], c[2], alpha)
    }

    #[test]
    fn colour_table_matches_reference_srgb() {
        // (input, expected 8-bit sRGB). References: CSS Color 4 sample code and culori.
        let table = [
            (
                abs(ColorSpace::Srgb, [1.0, 0.0, 0.0], 1.0),
                [255, 0, 0, 255],
            ),
            (
                abs(ColorSpace::Srgb, [0.2, 0.4, 0.6], 0.5),
                [51, 102, 153, 128],
            ),
            (
                abs(ColorSpace::Oklch, [0.627_955, 0.257_683, 29.2339], 1.0),
                [255, 0, 0, 255],
            ),
            (
                abs(ColorSpace::Oklab, [0.452_014, -0.032_457, -0.311_528], 1.0),
                [0, 0, 255, 255],
            ),
            (
                abs(ColorSpace::Oklch, [0.5, 0.0, 0.0], 1.0),
                [99, 99, 99, 255],
            ),
            (
                abs(ColorSpace::DisplayP3, [1.0, 1.0, 1.0], 1.0),
                [255, 255, 255, 255],
            ),
            (
                abs(
                    ColorSpace::SrgbLinear,
                    [0.214_041, 0.214_041, 0.214_041],
                    1.0,
                ),
                [128, 128, 128, 255],
            ),
        ];
        for (input, want) in table {
            let got = rgba(&input).to_srgb8();
            for (g, w) in got.iter().zip(want) {
                assert!(g.abs_diff(w) <= 1, "{input:?}: got {got:?}, want {want:?}");
            }
        }
    }

    #[test]
    fn out_of_gamut_colours_are_mapped_not_clamped() {
        let wide = abs(ColorSpace::Oklch, [0.7, 0.4, 150.0], 1.0);
        let mapped = rgba(&wide);
        assert!(mapped.channels().iter().all(|c| (0.0..=1.0).contains(c)));
        let [r, g, b, a] = *wide.to_color_space(ColorSpace::Srgb).raw_components();
        let clamped = Rgba::srgb(r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0), a);
        assert_ne!(mapped.to_srgb8(), clamped.to_srgb8());
    }

    #[test]
    fn none_components_count_as_zero() {
        let c = from_srgb_components(f32::NAN, 0.5, f32::NAN, f32::NAN);
        assert_eq!(c.to_srgb8(), [0, 128, 0, 255]);
    }
}
