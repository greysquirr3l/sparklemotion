//! The media features of a document, read from the window it is painted in.

use gpui::{Pixels, Size, Window, WindowAppearance};

use crate::domain::geometry::{Px, Scale};
use crate::domain::viewport::{ColorScheme, MediaFeatures, Viewport};

/// `prefers-color-scheme` for a window appearance.
pub(super) const fn color_scheme(appearance: WindowAppearance) -> ColorScheme {
    match appearance {
        WindowAppearance::Dark | WindowAppearance::VibrantDark => ColorScheme::Dark,
        WindowAppearance::Light | WindowAppearance::VibrantLight => ColorScheme::Light,
    }
}

/// The media features of a viewport of `width` by `height` logical pixels in `window`. `None`
/// for an empty viewport, which has nothing to lay out.
fn features(width: Pixels, height: Pixels, window: &Window) -> Option<MediaFeatures> {
    let scale = Scale::new(window.scale_factor()).unwrap_or(Scale::IDENTITY);
    let viewport = Viewport::new(Px(f32::from(width)), Px(f32::from(height)), scale).ok()?;
    Some(MediaFeatures {
        viewport,
        color_scheme: color_scheme(window.appearance()),
        ..MediaFeatures::default()
    })
}

/// A document that fills its bounds: the bounds are its viewport.
pub(super) fn for_bounds(size: Size<Pixels>, window: &Window) -> Option<MediaFeatures> {
    features(size.width, size.height, window)
}

/// A document as tall as its content: its width, and the window's height for `vh` units.
pub(super) fn for_content(width: Pixels, window: &Window) -> Option<MediaFeatures> {
    features(width, window.viewport_size().height, window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_appearances_prefer_dark() {
        assert_eq!(
            color_scheme(WindowAppearance::VibrantDark),
            ColorScheme::Dark
        );
        assert_eq!(color_scheme(WindowAppearance::Light), ColorScheme::Light);
    }
}
