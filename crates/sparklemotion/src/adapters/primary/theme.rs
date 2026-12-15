//! The active [`Theme`] of an app: one set of tokens for native views and documents.
//!
//! [`set_theme`] stores the theme as a GPUI global and refreshes every window. Documents
//! (feature `document`) observe it and write its tokens as `--theme-*` custom properties on
//! their root before that refresh paints, and native views read it with [`theme`] in `render`,
//! so both show the new theme in the same frame.

use std::borrow::Cow;
use std::sync::LazyLock;

use gpui::{App, Global};

use crate::domain::color::Rgba;
use crate::domain::theme::Theme;

/// The theme in effect, as a GPUI global.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveTheme(pub Theme);

impl Global for ActiveTheme {}

static DEFAULT: LazyLock<Theme> = LazyLock::new(Theme::default);

/// Makes `theme` the app's theme and repaints every window with it.
///
/// ```no_run
/// use sparklemotion::adapters::primary::theme::set_theme;
/// use sparklemotion::domain::theme::Theme;
///
/// # fn switch(cx: &mut gpui::App) {
/// set_theme(Theme::dark(), cx);
/// # }
/// ```
pub fn set_theme(theme: Theme, cx: &mut App) {
    cx.set_global(ActiveTheme(theme));
    cx.refresh_windows();
}

/// The app's theme: the one last set, or [`Theme::light`].
///
/// ```no_run
/// use gpui::{Styled as _, div};
/// use sparklemotion::adapters::primary::theme::{color, theme};
///
/// # fn panel(cx: &gpui::App) -> gpui::Div {
/// div().bg(color(theme(cx).surface))
/// # }
/// ```
#[must_use]
pub fn theme(cx: &App) -> &Theme {
    cx.try_global::<ActiveTheme>()
        .map_or(&DEFAULT, |active| &active.0)
}

/// A theme colour as GPUI takes it.
///
/// ```
/// use sparklemotion::adapters::primary::theme::color;
/// use sparklemotion::domain::color::Rgba;
///
/// let red = color(Rgba::srgb8(255, 0, 0, 255));
/// assert_eq!((red.r, red.g, red.b, red.a), (1.0, 0.0, 0.0, 1.0));
/// ```
#[must_use]
pub fn color(colour: Rgba) -> gpui::Rgba {
    let [r, g, b, a] = colour.to_srgb8();
    gpui::Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: f32::from(a) / 255.0,
    }
}

/// Registers font files the app bundles (TTF, OTF, TTC; WOFF and WOFF2 too for documents)
/// with GPUI and, with the `document` feature, with every document made afterwards. Call it
/// before opening windows.
///
/// # Errors
///
/// Returns GPUI's error for a font file it cannot read.
pub fn register_fonts(fonts: Vec<Vec<u8>>, cx: &mut App) -> Result<(), FontError> {
    #[cfg(feature = "document")]
    for font in &fonts {
        crate::adapters::secondary::engine::register_font(font.clone());
    }
    cx.text_system()
        .add_fonts(fonts.into_iter().map(Cow::Owned).collect())
        .map_err(|error| FontError(error.to_string()))
}

/// A font GPUI could not register, with GPUI's message.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("GPUI could not register a font: {0}")]
pub struct FontError(pub String);

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;

    #[test]
    fn the_theme_is_light_until_one_is_set() {
        let cx = TestAppContext::single();
        cx.update(|cx| {
            assert_eq!(theme(cx), &Theme::light());
            set_theme(Theme::dark(), cx);
            assert_eq!(theme(cx), &Theme::dark());
            assert_eq!(color(theme(cx).canvas), color(Theme::dark().canvas));
        });
    }

    #[test]
    fn registering_no_fonts_succeeds() {
        let cx = TestAppContext::single();
        assert_eq!(cx.update(|cx| register_fonts(Vec::new(), cx)), Ok(()));
        assert!(FontError("bad".into()).to_string().contains("bad"));
    }
}
