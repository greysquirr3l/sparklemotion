//! The window a document is laid out for, and the media features a stylesheet can query.

use super::geometry::{Px, Scale};

/// Failure to build a viewport from untrusted numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ViewportError {
    /// Width and height must be finite and greater than zero.
    #[error("viewport width and height must be finite and greater than zero")]
    InvalidSize,
}

/// The size of the layout viewport in CSS pixels and its device pixel ratio.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "RawViewport", into = "RawViewport")
)]
pub struct Viewport {
    width: Px,
    height: Px,
    scale: Scale,
}

impl Viewport {
    /// Parses a viewport.
    ///
    /// # Errors
    ///
    /// Returns [`ViewportError::InvalidSize`] when a side is zero, negative, or not finite.
    pub fn new(width: Px, height: Px, scale: Scale) -> Result<Self, ViewportError> {
        let ok = |side: Px| side.0.is_finite() && side.0 > 0.0;
        if ok(width) && ok(height) {
            Ok(Self {
                width,
                height,
                scale,
            })
        } else {
            Err(ViewportError::InvalidSize)
        }
    }

    /// Viewport width in CSS pixels.
    #[must_use]
    pub const fn width(self) -> Px {
        self.width
    }

    /// Viewport height in CSS pixels.
    #[must_use]
    pub const fn height(self) -> Px {
        self.height
    }

    /// Device pixels per CSS pixel; also the `resolution` media feature in `dppx`.
    #[must_use]
    pub const fn scale(self) -> Scale {
        self.scale
    }
}

impl Default for Viewport {
    /// 800 by 600 CSS pixels at scale 1.
    fn default() -> Self {
        Self {
            width: Px(800.0),
            height: Px(600.0),
            scale: Scale::IDENTITY,
        }
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
struct RawViewport {
    width: Px,
    height: Px,
    scale: Scale,
}

#[cfg(feature = "serde")]
impl TryFrom<RawViewport> for Viewport {
    type Error = ViewportError;
    fn try_from(raw: RawViewport) -> Result<Self, Self::Error> {
        Self::new(raw.width, raw.height, raw.scale)
    }
}

#[cfg(feature = "serde")]
impl From<Viewport> for RawViewport {
    fn from(v: Viewport) -> Self {
        Self {
            width: v.width,
            height: v.height,
            scale: v.scale,
        }
    }
}

/// The `prefers-color-scheme` media feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ColorScheme {
    /// `prefers-color-scheme: light`.
    #[default]
    Light,
    /// `prefers-color-scheme: dark`.
    Dark,
}

/// The `prefers-reduced-motion` media feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum MotionPreference {
    /// `prefers-reduced-motion: no-preference`.
    #[default]
    NoPreference,
    /// `prefers-reduced-motion: reduce`.
    Reduce,
}

/// The `hover` and `any-hover` media features: whether the pointer can hover over elements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum HoverCapability {
    /// `hover: hover`, a mouse or trackpad. The default for a desktop window.
    #[default]
    Hover,
    /// `hover: none`, a touch screen.
    None,
}

/// Everything the caller tells the cascade about the environment: viewport size and
/// resolution, colour scheme, motion preference, and whether the pointer hovers.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MediaFeatures {
    /// Viewport size and resolution.
    pub viewport: Viewport,
    /// `prefers-color-scheme`.
    pub color_scheme: ColorScheme,
    /// `prefers-reduced-motion`.
    pub motion: MotionPreference,
    /// `hover` and `any-hover`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub hover: HoverCapability,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_and_non_finite_sizes() {
        let s = Scale::IDENTITY;
        for (w, h) in [
            (0.0, 10.0),
            (10.0, -1.0),
            (f32::NAN, 5.0),
            (5.0, f32::INFINITY),
        ] {
            assert_eq!(
                Viewport::new(Px(w), Px(h), s),
                Err(ViewportError::InvalidSize)
            );
        }
        let ok = Viewport::new(Px(320.0), Px(480.0), s);
        assert_eq!(
            ok.map(|v| (v.width(), v.height())),
            Ok((Px(320.0), Px(480.0)))
        );
    }

    #[test]
    fn defaults_are_a_light_unscaled_800_by_600_window() {
        let m = MediaFeatures::default();
        assert_eq!(
            (m.viewport.width(), m.viewport.height()),
            (Px(800.0), Px(600.0))
        );
        assert_eq!(m.viewport.scale(), Scale::IDENTITY);
        assert_eq!(m.color_scheme, ColorScheme::Light);
        assert_eq!(m.motion, MotionPreference::NoPreference);
    }
}
