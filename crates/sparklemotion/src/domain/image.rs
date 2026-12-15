//! Raster images placed in the display list.

use super::geometry::{CornerRadii, Px, Rect, Size};
use super::ids::{NodeId, ResourceId};

/// How an image fits its box (`object-fit`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ImageFit {
    /// Stretch to the box, ignoring aspect ratio.
    Fill,
    /// Scale to fit inside the box, keeping aspect ratio.
    Contain,
    /// Scale to cover the box, keeping aspect ratio, cropping the overflow.
    Cover,
    /// Draw at the natural size.
    None,
    /// Like `None` or `Contain`, whichever is smaller.
    ScaleDown,
}

impl ImageFit {
    /// The size an image of `natural` size paints at inside `container` (CSS Images 3, 5.5).
    ///
    /// A natural size with a zero or non-finite side has no aspect ratio, so the image fills the
    /// container.
    ///
    /// ```
    /// use sparklemotion::domain::geometry::{Px, Size};
    /// use sparklemotion::domain::image::ImageFit;
    ///
    /// let painted = ImageFit::Contain.fitted(
    ///     Size::new(Px(100.0), Px(100.0)),
    ///     Size::new(Px(200.0), Px(100.0)),
    /// );
    /// assert_eq!(painted, Size::new(Px(100.0), Px(50.0)));
    /// ```
    #[must_use]
    pub fn fitted(self, container: Size, natural: Size) -> Size {
        let (cw, ch) = (container.width.get(), container.height.get());
        let (nw, nh) = (natural.width.get(), natural.height.get());
        let usable = |v: f32| v.is_finite() && v > 0.0;
        if !usable(nw) || !usable(nh) {
            return container;
        }
        let scaled = |ratio: f32| Size::new(Px(nw * ratio), Px(nh * ratio));
        let contain = scaled((cw / nw).min(ch / nh));
        match self {
            Self::Fill => container,
            Self::None => natural,
            Self::Contain => contain,
            Self::Cover => scaled((cw / nw).max(ch / nh)),
            Self::ScaleDown => {
                if nw <= contain.width.get() {
                    natural
                } else {
                    contain
                }
            }
        }
    }
}

/// An image drawn into a box.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ImageItem {
    /// The node this item was built from.
    pub node: NodeId,
    /// The image, held in the resource table.
    pub resource: ResourceId,
    /// The box the image is drawn into.
    pub rect: Rect,
    /// How the image fits the box.
    pub fit: ImageFit,
    /// Corner rounding applied to the image only.
    pub radii: CornerRadii,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(w: f32, h: f32) -> Size {
        Size::new(Px(w), Px(h))
    }

    #[test]
    fn every_fit_matches_css_images_3() {
        let container = size(100.0, 100.0);
        let wide = size(200.0, 100.0);
        assert_eq!(ImageFit::Fill.fitted(container, wide), container);
        assert_eq!(ImageFit::None.fitted(container, wide), wide);
        assert_eq!(ImageFit::Contain.fitted(container, wide), size(100.0, 50.0));
        assert_eq!(ImageFit::Cover.fitted(container, wide), size(200.0, 100.0));
        assert_eq!(
            ImageFit::ScaleDown.fitted(container, wide),
            size(100.0, 50.0)
        );
        assert_eq!(
            ImageFit::ScaleDown.fitted(container, size(20.0, 10.0)),
            size(20.0, 10.0)
        );
    }

    #[test]
    fn a_natural_size_without_a_ratio_fills_the_box() {
        let container = size(30.0, 40.0);
        assert_eq!(
            ImageFit::Contain.fitted(container, size(0.0, 10.0)),
            container
        );
        assert_eq!(
            ImageFit::Cover.fitted(container, size(f32::NAN, 10.0)),
            container
        );
    }
}
