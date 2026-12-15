//! One theme for documents and native GPUI code.
//!
//! A [`Theme`] is a set of design tokens: a surface ladder (canvas, surface, elevated,
//! overlay), text, border and accent colours, and a corner radius. Documents see them as CSS
//! custom properties on the root element (`var(--theme-surface)`); native code reads the same
//! values from the struct. The GPUI adapter keeps the active theme and switches both at once.

use super::color::Rgba;

/// Design tokens shared by documents and native views.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Theme {
    /// The window background, lowest on the ladder.
    pub canvas: Rgba,
    /// Panels and cards on the canvas.
    pub surface: Rgba,
    /// Raised content: menus, popovers, toolbars.
    pub elevated: Rgba,
    /// The top layer: dialogs and the backdrop behind them.
    pub overlay: Rgba,
    /// Body text.
    pub text: Rgba,
    /// Secondary text.
    pub text_muted: Rgba,
    /// Lines between things.
    pub border: Rgba,
    /// The accent colour of controls and links.
    pub accent: Rgba,
    /// Text on the accent colour.
    pub on_accent: Rgba,
    /// Corner radius of controls, in CSS pixels.
    pub radius: f32,
}

impl Theme {
    /// A light theme.
    #[must_use]
    pub fn light() -> Self {
        Self {
            canvas: Rgba::srgb8(0xf6, 0xf5, 0xfb, 0xff),
            surface: Rgba::srgb8(0xff, 0xff, 0xff, 0xff),
            elevated: Rgba::srgb8(0xff, 0xff, 0xff, 0xff),
            overlay: Rgba::srgb8(0x1d, 0x1b, 0x26, 0x66),
            text: Rgba::srgb8(0x1d, 0x1b, 0x26, 0xff),
            text_muted: Rgba::srgb8(0x6c, 0x68, 0x80, 0xff),
            border: Rgba::srgb8(0xe3, 0xe0, 0xee, 0xff),
            accent: Rgba::srgb8(0x7c, 0x5c, 0xff, 0xff),
            on_accent: Rgba::srgb8(0xff, 0xff, 0xff, 0xff),
            radius: 6.0,
        }
    }

    /// A dark theme.
    #[must_use]
    pub fn dark() -> Self {
        Self {
            canvas: Rgba::srgb8(0x15, 0x14, 0x1b, 0xff),
            surface: Rgba::srgb8(0x1e, 0x1c, 0x26, 0xff),
            elevated: Rgba::srgb8(0x27, 0x25, 0x31, 0xff),
            overlay: Rgba::srgb8(0x00, 0x00, 0x00, 0x99),
            text: Rgba::srgb8(0xec, 0xeb, 0xf3, 0xff),
            text_muted: Rgba::srgb8(0x9b, 0x97, 0xae, 0xff),
            border: Rgba::srgb8(0x2c, 0x29, 0x37, 0xff),
            accent: Rgba::srgb8(0x9b, 0x8c, 0xff, 0xff),
            on_accent: Rgba::srgb8(0x15, 0x14, 0x1b, 0xff),
            radius: 6.0,
        }
    }

    /// The tokens as CSS custom properties, in a fixed order.
    ///
    /// ```
    /// use sparklemotion::domain::theme::Theme;
    ///
    /// let props = Theme::light().custom_properties();
    /// assert!(props.contains(&("--theme-surface", "rgb(255 255 255 / 1)".to_owned())));
    /// assert!(props.contains(&("--theme-radius", "6px".to_owned())));
    /// ```
    #[must_use]
    pub fn custom_properties(&self) -> Vec<(&'static str, String)> {
        let colours = [
            ("--theme-canvas", self.canvas),
            ("--theme-surface", self.surface),
            ("--theme-elevated", self.elevated),
            ("--theme-overlay", self.overlay),
            ("--theme-text", self.text),
            ("--theme-text-muted", self.text_muted),
            ("--theme-border", self.border),
            ("--theme-accent", self.accent),
            ("--theme-on-accent", self.on_accent),
        ];
        let mut out: Vec<(&'static str, String)> = colours
            .iter()
            .map(|(name, colour)| (*name, css_colour(*colour)))
            .collect();
        let radius = if self.radius.is_finite() {
            self.radius.max(0.0)
        } else {
            0.0
        };
        out.push(("--theme-radius", format!("{radius}px")));
        out
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::light()
    }
}

/// `rgb(r g b / a)` of a colour in sRGB.
fn css_colour(colour: Rgba) -> String {
    let [r, g, b, a] = colour.to_srgb8();
    let alpha = f32::from(a) / 255.0;
    // Two decimals are below what an 8-bit alpha can tell apart.
    let alpha = (alpha * 100.0).round() / 100.0;
    format!("rgb({r} {g} {b} / {alpha})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_token_has_a_property() {
        let props = Theme::dark().custom_properties();
        assert_eq!(props.len(), 10);
        assert!(props.iter().all(|(name, _)| name.starts_with("--theme-")));
        assert!(props.contains(&("--theme-overlay", "rgb(0 0 0 / 0.6)".to_owned())));
    }

    #[test]
    fn a_radius_that_is_not_a_length_is_zero() {
        let theme = Theme {
            radius: f32::NAN,
            ..Theme::light()
        };
        assert!(
            theme
                .custom_properties()
                .contains(&("--theme-radius", "0px".to_owned()))
        );
    }
}
