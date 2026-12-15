//! Colours and colour spaces.
//!
//! An [`Rgba`] keeps the numbers it was given, tagged with the RGB space they are encoded in,
//! so a Display P3 colour is not silently squeezed into sRGB. Conversion helpers are pure.

use super::oklab::Oklab;

/// An RGB space a stored colour can be encoded in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum RgbSpace {
    /// sRGB with the sRGB transfer curve (CSS `rgb()`, hex).
    Srgb,
    /// sRGB primaries with a linear transfer curve.
    LinearSrgb,
    /// Display P3 primaries with the sRGB transfer curve (CSS `color(display-p3 ...)`).
    DisplayP3,
}

/// A space in which gradient stops are interpolated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ColorSpace {
    /// Interpolate encoded sRGB (the CSS default).
    Srgb,
    /// Interpolate linear-light sRGB.
    LinearSrgb,
    /// Interpolate encoded Display P3.
    DisplayP3,
    /// Interpolate in Oklab.
    Oklab,
}

/// A colour with straight (not premultiplied) alpha.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Rgba {
    /// Red, nominally 0 to 1; wide-gamut values may fall outside.
    pub r: f32,
    /// Green, nominally 0 to 1.
    pub g: f32,
    /// Blue, nominally 0 to 1.
    pub b: f32,
    /// Alpha, 0 to 1.
    pub a: f32,
    /// The space `r`, `g`, `b` are encoded in.
    pub space: RgbSpace,
}

/// Rows map linear Display P3 to linear sRGB.
const P3_TO_SRGB: [[f32; 3]; 3] = [
    [1.224_940_2, -0.224_940_4, 0.0],
    [-0.042_056_9, 1.042_057_1, 0.0],
    [-0.019_637_6, -0.078_636_1, 1.098_273_5],
];

/// Rows map linear sRGB to linear Display P3.
const SRGB_TO_P3: [[f32; 3]; 3] = [
    [0.822_461_97, 0.177_538_04, 0.0],
    [0.033_194_2, 0.966_805_8, 0.0],
    [0.017_082_63, 0.072_397_44, 0.910_519_96],
];

fn apply(matrix: &[[f32; 3]; 3], [r, g, b]: [f32; 3]) -> [f32; 3] {
    let row = |m: &[f32; 3]| m.iter().zip([r, g, b]).map(|(k, c)| k * c).sum::<f32>();
    let [m0, m1, m2] = matrix;
    [row(m0), row(m1), row(m2)]
}

/// Decodes one sRGB-encoded channel to linear light. Negative inputs mirror the curve.
#[must_use]
pub fn srgb_to_linear(c: f32) -> f32 {
    let x = c.abs();
    let lin = if x <= 0.040_45 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    };
    lin.copysign(c)
}

/// Encodes one linear-light channel with the sRGB curve. Negative inputs mirror the curve.
#[must_use]
#[expect(
    clippy::suboptimal_flops,
    reason = "matches the published sRGB formula"
)]
pub fn linear_to_srgb(c: f32) -> f32 {
    let x = c.abs();
    let enc = if x <= 0.003_130_8 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    };
    enc.copysign(c)
}

impl Rgba {
    /// Opaque black.
    pub const BLACK: Self = Self::srgb(0.0, 0.0, 0.0, 1.0);
    /// Fully transparent black.
    pub const TRANSPARENT: Self = Self::srgb(0.0, 0.0, 0.0, 0.0);

    /// An sRGB-encoded colour. Alpha is clamped to 0 to 1 (NaN becomes 1).
    #[must_use]
    pub const fn srgb(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self::new(r, g, b, a, RgbSpace::Srgb)
    }

    /// A linear-light sRGB colour.
    #[must_use]
    pub const fn linear(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self::new(r, g, b, a, RgbSpace::LinearSrgb)
    }

    /// A Display P3 colour (sRGB transfer curve).
    #[must_use]
    pub const fn display_p3(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self::new(r, g, b, a, RgbSpace::DisplayP3)
    }

    /// A colour in any RGB space. Alpha is clamped to 0 to 1 (NaN becomes 1).
    #[must_use]
    pub const fn new(r: f32, g: f32, b: f32, a: f32, space: RgbSpace) -> Self {
        let a = if a.is_nan() { 1.0 } else { a.clamp(0.0, 1.0) };
        Self { r, g, b, a, space }
    }

    /// An sRGB colour from 8-bit channels.
    #[must_use]
    #[expect(
        clippy::many_single_char_names,
        reason = "r, g, b, a are the channel names"
    )]
    pub fn srgb8(r: u8, g: u8, b: u8, a: u8) -> Self {
        let f = |v: u8| f32::from(v) / 255.0;
        Self::srgb(f(r), f(g), f(b), f(a))
    }

    /// True when alpha is 1.
    #[must_use]
    pub fn is_opaque(&self) -> bool {
        self.a >= 1.0
    }

    /// The colour as linear-light sRGB. Display P3 values outside the sRGB gamut keep
    /// out-of-range components.
    #[must_use]
    pub fn to_linear_srgb(&self) -> Self {
        let rgb = [self.r, self.g, self.b];
        let [r, g, b] = match self.space {
            RgbSpace::LinearSrgb => rgb,
            RgbSpace::Srgb => rgb.map(srgb_to_linear),
            RgbSpace::DisplayP3 => apply(&P3_TO_SRGB, rgb.map(srgb_to_linear)),
        };
        Self::linear(r, g, b, self.a)
    }

    /// The colour encoded as sRGB. Display P3 values outside the sRGB gamut are not clamped.
    #[must_use]
    pub fn to_srgb(&self) -> Self {
        if self.space == RgbSpace::Srgb {
            return *self;
        }
        let [r, g, b] = self.to_linear_srgb().channels().map(linear_to_srgb);
        Self::srgb(r, g, b, self.a)
    }

    /// The colour encoded as Display P3.
    #[must_use]
    pub fn to_display_p3(&self) -> Self {
        if self.space == RgbSpace::DisplayP3 {
            return *self;
        }
        let [r, g, b] = apply(&SRGB_TO_P3, self.to_linear_srgb().channels()).map(linear_to_srgb);
        Self::display_p3(r, g, b, self.a)
    }

    /// The colour in Oklab, dropping alpha.
    #[must_use]
    pub fn to_oklab(&self) -> Oklab {
        Oklab::from_linear_srgb(self.to_linear_srgb().channels())
    }

    /// An sRGB colour from Oklab and alpha. Out-of-gamut results are not clamped.
    #[must_use]
    pub fn from_oklab(lab: Oklab, alpha: f32) -> Self {
        let [r, g, b] = lab.to_linear_srgb();
        Self::linear(r, g, b, alpha).to_srgb()
    }

    /// The channels as an array, without alpha.
    #[must_use]
    pub const fn channels(&self) -> [f32; 3] {
        [self.r, self.g, self.b]
    }

    /// The colour as 8-bit sRGB, clamped to the sRGB gamut.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "each value is clamped to 0..=255 before the cast"
    )]
    pub fn to_srgb8(&self) -> [u8; 4] {
        let s = self.to_srgb();
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [q(s.r), q(s.g), q(s.b), q(s.a)]
    }
}

/// Mixes two colours in a space, as CSS Images 4 specifies: the colours are premultiplied
/// before they are interpolated, and unpremultiplied again afterwards.
///
/// ```
/// use sparklemotion::domain::color::{ColorSpace, Rgba, mix_colors};
///
/// let red = Rgba::srgb(1.0, 0.0, 0.0, 1.0);
/// let blue = Rgba::srgb(0.0, 0.0, 1.0, 1.0);
/// let middle = mix_colors(red, blue, 0.5, ColorSpace::Srgb);
/// assert!((middle.r - 0.5).abs() < 1e-5);
/// assert!((middle.b - 0.5).abs() < 1e-5);
/// ```
#[must_use]
pub fn mix_colors(a: Rgba, b: Rgba, t: f32, space: ColorSpace) -> Rgba {
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let alpha = (b.a - a.a).mul_add(t, a.a);
    let lerp = |x: f32, y: f32| (y - x).mul_add(t, x);
    let unpremultiply = |v: f32| if alpha > 0.0 { v / alpha } else { 0.0 };
    match space {
        ColorSpace::Srgb => {
            let (sa, sb) = (a.gamut_mapped_srgb(), b.gamut_mapped_srgb());
            Rgba::srgb(
                unpremultiply(lerp(sa.r * sa.a, sb.r * sb.a)),
                unpremultiply(lerp(sa.g * sa.a, sb.g * sb.a)),
                unpremultiply(lerp(sa.b * sa.a, sb.b * sb.a)),
                alpha,
            )
        }
        ColorSpace::LinearSrgb => {
            let (la, lb) = (a.to_linear_srgb(), b.to_linear_srgb());
            Rgba::srgb(
                unpremultiply(lerp(la.r * la.a, lb.r * lb.a)),
                unpremultiply(lerp(la.g * la.a, lb.g * lb.a)),
                unpremultiply(lerp(la.b * la.a, lb.b * lb.a)),
                alpha,
            )
            .to_srgb()
        }
        ColorSpace::DisplayP3 => {
            let (pa, pb) = (a.to_display_p3(), b.to_display_p3());
            Rgba::srgb(
                unpremultiply(lerp(pa.r * pa.a, pb.r * pb.a)),
                unpremultiply(lerp(pa.g * pa.a, pb.g * pb.a)),
                unpremultiply(lerp(pa.b * pa.a, pb.b * pb.a)),
                alpha,
            )
            .to_srgb()
        }
        ColorSpace::Oklab => {
            let (la, lb) = (a.to_oklab(), b.to_oklab());
            let mixed = Oklab {
                l: unpremultiply(lerp(la.l * a.a, lb.l * b.a)),
                a: unpremultiply(lerp(la.a * a.a, lb.a * b.a)),
                b: unpremultiply(lerp(la.b * a.a, lb.b * b.a)),
            };
            Rgba::from_oklab(mixed, alpha)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOL: f32 = 1e-4;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < TOL
    }

    #[test]
    fn transfer_curve_reference_values() {
        // IEC 61966-2-1 reference points.
        assert!(near(srgb_to_linear(0.0), 0.0));
        assert!(near(srgb_to_linear(1.0), 1.0));
        assert!(near(srgb_to_linear(0.5), 0.214_041));
        assert!(near(srgb_to_linear(0.04), 0.04 / 12.92));
        assert!(near(linear_to_srgb(0.214_041), 0.5));
        assert!(near(linear_to_srgb(0.002), 0.002 * 12.92));
    }

    #[test]
    fn transfer_curve_round_trips_and_mirrors_negatives() {
        for i in 0..=20_u8 {
            let c = f32::from(i) / 20.0;
            assert!(near(linear_to_srgb(srgb_to_linear(c)), c));
        }
        assert!(near(srgb_to_linear(-0.5), -0.214_041));
    }

    #[test]
    fn srgb8_round_trips() {
        for v in [0_u8, 1, 51, 128, 200, 255] {
            assert_eq!(Rgba::srgb8(v, v, v, v).to_srgb8(), [v; 4]);
        }
    }

    #[test]
    fn alpha_is_clamped() {
        assert!(near(Rgba::srgb(0.0, 0.0, 0.0, 3.0).a, 1.0));
        assert!(near(Rgba::srgb(0.0, 0.0, 0.0, -1.0).a, 0.0));
        assert!(near(Rgba::srgb(0.0, 0.0, 0.0, f32::NAN).a, 1.0));
    }

    #[test]
    fn display_p3_keeps_values_and_converts_on_request() {
        let p3 = Rgba::display_p3(1.0, 1.0, 1.0, 1.0);
        assert_eq!(p3.space, RgbSpace::DisplayP3);
        let white = p3.to_srgb();
        assert!(near(white.r, 1.0) && near(white.g, 1.0) && near(white.b, 1.0));
        // Pure P3 red is outside sRGB: red above 1, green and blue below 0.
        let red = Rgba::display_p3(1.0, 0.0, 0.0, 1.0).to_srgb();
        assert!(red.r > 1.0 && red.g < 0.0);
        let back = red.to_display_p3();
        assert!(near(back.r, 1.0) && near(back.g, 0.0) && near(back.b, 0.0));
    }

    #[test]
    fn oklab_matches_reference_through_srgb() {
        let lab = Rgba::srgb(1.0, 0.0, 0.0, 1.0).to_oklab();
        assert!(near(lab.l, 0.627_955) && near(lab.a, 0.224_863) && near(lab.b, 0.125_846));
        let white = Rgba::srgb(1.0, 1.0, 1.0, 1.0).to_oklab();
        assert!(near(white.l, 1.0) && near(white.a, 0.0) && near(white.b, 0.0));
    }

    #[test]
    fn oklab_round_trips_through_srgb() {
        let c = Rgba::srgb(0.2, 0.6, 0.9, 0.5);
        let back = Rgba::from_oklab(c.to_oklab(), c.a);
        assert!(near(back.r, c.r) && near(back.g, c.g) && near(back.b, c.b));
        assert!(near(back.a, 0.5));
    }
}
