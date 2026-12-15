//! CSS Color 4 gamut mapping into sRGB.
//!
//! A computed colour such as `oklch(0.7 0.4 150)` or `color(display-p3 1 0 0)` can lie outside
//! the sRGB cube. Clamping each channel shifts its hue, so the CSS Color Module Level 4
//! algorithm (section 13.2) reduces Oklch chroma until the clipped colour is within a
//! just-noticeable difference of the unclipped one. Lightness and hue stay fixed.

#![expect(
    clippy::suboptimal_flops,
    clippy::many_single_char_names,
    reason = "colour maths is written one term per channel, as in the spec"
)]

use super::color::Rgba;
use super::oklab::Oklab;

/// Largest Oklab distance the spec allows between a clipped colour and the colour it replaces.
const JND: f32 = 0.02;
/// Chroma search precision, from the spec.
const EPSILON: f32 = 0.0001;
/// Slack for float error when testing whether a linear channel is inside 0 to 1.
const GAMUT_SLACK: f32 = 1e-5;
/// The search halves a range under 2 so 64 steps are far more than the precision needs; the cap
/// only guarantees termination for NaN input.
const MAX_STEPS: u32 = 64;

fn in_gamut([r, g, b]: [f32; 3]) -> bool {
    [r, g, b]
        .iter()
        .all(|c| *c >= -GAMUT_SLACK && *c <= 1.0 + GAMUT_SLACK)
}

fn clip([r, g, b]: [f32; 3]) -> [f32; 3] {
    [r, g, b].map(|c| c.clamp(0.0, 1.0))
}

fn distance(a: Oklab, b: Oklab) -> f32 {
    let (dl, da, db) = (a.l - b.l, a.a - b.a, a.b - b.b);
    (dl * dl + da * da + db * db).sqrt()
}

/// Maps an Oklab colour into linear sRGB with channels in 0 to 1.
///
/// NaN components become black. The result is deterministic and never panics.
#[must_use]
pub fn map_oklab_to_linear_srgb(lab: Oklab) -> [f32; 3] {
    if lab.l.is_nan() || lab.a.is_nan() || lab.b.is_nan() {
        return [0.0; 3];
    }
    if lab.l >= 1.0 {
        return [1.0; 3];
    }
    if lab.l <= 0.0 {
        return [0.0; 3];
    }
    let direct = lab.to_linear_srgb();
    if in_gamut(direct) {
        return clip(direct);
    }
    let chroma = lab.a.hypot(lab.b);
    let hue = lab.b.atan2(lab.a);
    let at = |c: f32| Oklab::new(lab.l, c * hue.cos(), c * hue.sin());

    let clipped = clip(direct);
    if distance(Oklab::from_linear_srgb(clipped), lab) < JND {
        return clipped;
    }
    let (mut min, mut max) = (0.0_f32, chroma);
    let mut min_in_gamut = true;
    let mut best = clipped;
    for _ in 0..MAX_STEPS {
        if max - min <= EPSILON {
            break;
        }
        let mid = f32::midpoint(min, max);
        let candidate = at(mid);
        let rgb = candidate.to_linear_srgb();
        if min_in_gamut && in_gamut(rgb) {
            min = mid;
            best = clip(rgb);
            continue;
        }
        let clipped = clip(rgb);
        let error = distance(Oklab::from_linear_srgb(clipped), candidate);
        if error < JND {
            best = clipped;
            if JND - error < EPSILON {
                return clipped;
            }
            min_in_gamut = false;
            min = mid;
        } else {
            max = mid;
        }
    }
    best
}

impl Rgba {
    /// The colour as sRGB inside the gamut, mapped with the CSS Color 4 algorithm.
    ///
    /// A colour already inside sRGB comes back unchanged apart from float rounding. Alpha is
    /// kept. Use this for any colour that came from `oklch()`, `oklab()`, `color-mix()` or
    /// `color(display-p3 ...)`.
    ///
    /// ```
    /// use sparklemotion::domain::color::Rgba;
    ///
    /// let mapped = Rgba::display_p3(1.0, 0.0, 0.0, 1.0).gamut_mapped_srgb();
    /// assert!(mapped.r <= 1.0 && mapped.g >= 0.0 && mapped.b >= 0.0);
    /// ```
    #[must_use]
    pub fn gamut_mapped_srgb(&self) -> Self {
        let linear = self.to_linear_srgb();
        let channels = linear.channels();
        if in_gamut(channels) {
            return Self::linear(
                channels[0].clamp(0.0, 1.0),
                channels[1].clamp(0.0, 1.0),
                channels[2].clamp(0.0, 1.0),
                self.a,
            )
            .to_srgb();
        }
        let [r, g, b] = map_oklab_to_linear_srgb(Oklab::from_linear_srgb(channels));
        Self::linear(r, g, b, self.a).to_srgb()
    }

    /// An sRGB colour from Oklch (lightness 0 to 1, chroma, hue in degrees), gamut mapped.
    #[must_use]
    pub fn from_oklch(l: f32, c: f32, hue_degrees: f32, alpha: f32) -> Self {
        let h = hue_degrees.to_radians();
        let lab = Oklab::new(l, c * h.cos(), c * h.sin());
        let [r, g, b] = map_oklab_to_linear_srgb(lab);
        Self::linear(r, g, b, alpha).to_srgb()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(c: Rgba) -> [u8; 4] {
        c.to_srgb8()
    }

    #[test]
    fn in_gamut_oklch_matches_reference_srgb() {
        // Reference values from the CSS Color 4 sample conversion code and culori.
        assert_eq!(
            hex(Rgba::from_oklch(0.627_955, 0.257_683, 29.2339, 1.0)),
            [255, 0, 0, 255]
        );
        assert_eq!(
            hex(Rgba::from_oklch(0.866_44, 0.294_827, 142.4953, 1.0)),
            [0, 255, 0, 255]
        );
        assert_eq!(
            hex(Rgba::from_oklch(0.452_014, 0.313_214, 264.052, 1.0)),
            [0, 0, 255, 255]
        );
        assert_eq!(
            hex(Rgba::from_oklch(1.0, 0.0, 0.0, 1.0)),
            [255, 255, 255, 255]
        );
        assert_eq!(hex(Rgba::from_oklch(0.0, 0.0, 0.0, 1.0)), [0, 0, 0, 255]);
        // oklch(50% 0 0) is #636363.
        assert_eq!(hex(Rgba::from_oklch(0.5, 0.0, 0.0, 1.0)), [99, 99, 99, 255]);
        // oklch(0.7 0.1 250): inside sRGB, no mapping needed; keeps alpha.
        let c = Rgba::from_oklch(0.7, 0.1, 250.0, 0.5);
        assert_eq!(hex(c)[3], 128);
    }

    #[test]
    fn out_of_gamut_oklch_lands_inside_with_lightness_and_hue_kept() {
        for (l, c, h) in [
            (0.7, 0.4, 150.0),
            (0.9, 0.3, 200.0),
            (0.3, 0.35, 320.0),
            (0.6, 0.5, 30.0),
        ] {
            let mapped = Rgba::from_oklch(l, c, h, 1.0);
            for v in mapped.channels() {
                assert!(
                    (-1e-4..=1.0 + 1e-4).contains(&v),
                    "{l} {c} {h} -> {mapped:?}"
                );
            }
            let lab = mapped.to_oklab();
            assert!(
                (lab.l - l).abs() < 0.05,
                "lightness drifted: {lab:?} vs {l}"
            );
            let hue = lab.b.atan2(lab.a).to_degrees().rem_euclid(360.0);
            assert!((hue - h).abs() < 6.0, "hue drifted: {hue} vs {h}");
            assert!(lab.a.hypot(lab.b) < c, "chroma was not reduced");
        }
    }

    #[test]
    fn mapping_differs_from_channel_clamping() {
        // Clamping oklch(0.7 0.4 150) channel by channel changes the hue; the spec algorithm
        // keeps it, so the two results differ.
        let lab = Oklab::new(
            0.7,
            0.4 * 150_f32.to_radians().cos(),
            0.4 * 150_f32.to_radians().sin(),
        );
        let clamped = Rgba::linear(
            lab.to_linear_srgb()[0],
            lab.to_linear_srgb()[1],
            lab.to_linear_srgb()[2],
            1.0,
        )
        .to_srgb8();
        assert_ne!(hex(Rgba::from_oklch(0.7, 0.4, 150.0, 1.0)), clamped);
    }

    #[test]
    fn display_p3_colours_map_into_srgb() {
        let white = Rgba::display_p3(1.0, 1.0, 1.0, 1.0).gamut_mapped_srgb();
        assert_eq!(hex(white), [255, 255, 255, 255]);
        let red = Rgba::display_p3(1.0, 0.0, 0.0, 1.0).gamut_mapped_srgb();
        assert!(red.r > 0.9 && red.g >= 0.0 && red.b >= 0.0 && red.r <= 1.0);
        // An sRGB colour passes through.
        let plain = Rgba::srgb(0.2, 0.4, 0.6, 0.3).gamut_mapped_srgb();
        assert_eq!(hex(plain), Rgba::srgb(0.2, 0.4, 0.6, 0.3).to_srgb8());
    }

    #[test]
    fn hostile_numbers_do_not_panic() {
        for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -1e30] {
            let c = Rgba::from_oklch(v, v, v, v).gamut_mapped_srgb();
            let _ = c.to_srgb8();
            let _ = Rgba::display_p3(v, 0.0, v, 1.0).gamut_mapped_srgb();
        }
    }
}
