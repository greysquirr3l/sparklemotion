//! Stacking contexts: opacity, transform, filters, blending, masks, and isolation.

use super::color::Rgba;
use super::fill::Fill;
use super::geometry::{Affine2, Matrix3d, Point, Px, Rect, RoundedRect};
use super::ids::{NodeId, ResourceId};

/// Opacity, always within 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(from = "f32", into = "f32"))]
pub struct Opacity(f32);

impl Opacity {
    /// Fully opaque.
    pub const OPAQUE: Self = Self(1.0);

    /// Clamps a number into 0 to 1; NaN becomes fully opaque.
    #[must_use]
    pub const fn new(value: f32) -> Self {
        if value.is_nan() {
            Self(1.0)
        } else {
            Self(value.clamp(0.0, 1.0))
        }
    }

    /// The opacity as a number.
    #[must_use]
    pub const fn get(self) -> f32 {
        self.0
    }

    /// True when the opacity is 1.
    #[must_use]
    pub fn is_opaque(self) -> bool {
        self.0 >= 1.0
    }
}

impl From<f32> for Opacity {
    fn from(value: f32) -> Self {
        Self::new(value)
    }
}

impl From<Opacity> for f32 {
    fn from(opacity: Opacity) -> Self {
        opacity.0
    }
}

/// The transform applied to a stacking context's subtree.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Transform {
    /// No transform.
    #[default]
    Identity,
    /// A 2D transform.
    Affine(Affine2),
    /// A 3D transform, possibly with perspective.
    Matrix(Matrix3d),
}

impl Transform {
    /// True when the transform changes nothing.
    #[must_use]
    pub fn is_identity(&self) -> bool {
        match self {
            Self::Identity => true,
            Self::Affine(t) => t.is_identity(),
            Self::Matrix(m) => m.is_identity(),
        }
    }

    /// How far the transform moves its subtree, when moving it by whole CSS pixels is all it
    /// does (the identity moves it by zero). `None` for every other transform.
    ///
    /// ```
    /// use sparklemotion::domain::geometry::{Point, Px};
    /// use sparklemotion::domain::stacking::Transform;
    /// use sparklemotion::domain::transform::Affine2;
    ///
    /// let up = Transform::Affine(Affine2::translate(0.0, -10.0));
    /// assert_eq!(up.whole_translation(), Some(Point::new(Px(0.0), Px(-10.0))));
    /// let between = Transform::Affine(Affine2::translate(0.0, -9.5));
    /// assert_eq!(between.whole_translation(), None);
    /// ```
    #[must_use]
    pub fn whole_translation(&self) -> Option<Point> {
        /// How far from a whole pixel a move may be: the rounding of the moves to and from the
        /// transform origin, far below what a pixel shows.
        const SLACK: f32 = 1.0 / 256.0;
        let affine = match self {
            Self::Identity => return Some(Point::default()),
            Self::Affine(t) => *t,
            Self::Matrix(m) => m.as_affine()?,
        };
        let (x, y) = (affine.e.round(), affine.f.round());
        let moves_only = Affine2 {
            e: 0.0,
            f: 0.0,
            ..affine
        }
        .is_identity();
        (moves_only && (affine.e - x).abs() <= SLACK && (affine.f - y).abs() <= SLACK)
            .then(|| Point::new(Px(x), Px(y)))
    }
}

/// One CSS filter function.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Filter {
    /// `blur()` with a standard deviation.
    Blur(Px),
    /// `brightness()`.
    Brightness(f32),
    /// `contrast()`.
    Contrast(f32),
    /// `grayscale()`.
    Grayscale(f32),
    /// `hue-rotate()` in degrees.
    HueRotate(f32),
    /// `invert()`.
    Invert(f32),
    /// `opacity()` as a filter.
    Opacity(f32),
    /// `saturate()`.
    Saturate(f32),
    /// `sepia()`.
    Sepia(f32),
    /// `drop-shadow()`.
    DropShadow {
        /// Horizontal offset.
        offset_x: Px,
        /// Vertical offset.
        offset_y: Px,
        /// Blur radius.
        blur: Px,
        /// Shadow colour.
        color: Rgba,
    },
}

/// A CSS `mix-blend-mode` or `background-blend-mode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum BlendMode {
    /// Plain alpha-over.
    #[default]
    Normal,
    /// Multiply.
    Multiply,
    /// Screen.
    Screen,
    /// Overlay.
    Overlay,
    /// Darken.
    Darken,
    /// Lighten.
    Lighten,
    /// Colour dodge.
    ColorDodge,
    /// Colour burn.
    ColorBurn,
    /// Hard light.
    HardLight,
    /// Soft light.
    SoftLight,
    /// Difference.
    Difference,
    /// Exclusion.
    Exclusion,
    /// Hue.
    Hue,
    /// Saturation.
    Saturation,
    /// Colour.
    Color,
    /// Luminosity.
    Luminosity,
}

/// Whether the context forms an isolated group for blending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Isolation {
    /// The context only isolates when something else forces it to.
    #[default]
    Auto,
    /// `isolation: isolate`.
    Isolate,
}

/// What a mask reads its coverage from.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum MaskSource {
    /// An image in the resource table.
    Image(ResourceId),
    /// A gradient.
    Gradient(Fill),
}

/// Which channel of the mask source gives coverage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum MaskMode {
    /// The alpha channel.
    Alpha,
    /// The luminance.
    Luminance,
}

/// A `mask-image` layer.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Mask {
    /// Where the coverage comes from.
    pub source: MaskSource,
    /// The area the mask covers.
    pub rect: Rect,
    /// Which channel is read.
    pub mode: MaskMode,
}

/// Starts a stacking context; items up to the matching [`PopStackingContextItem`] belong to it.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PushStackingContextItem {
    /// The node that forms the context.
    pub node: NodeId,
    /// Bounds of the context's content, used to size an offscreen group.
    pub bounds: Rect,
    /// The element's border box with its corner radii, in document space before the
    /// transform. `backdrop-filter` shows the filtered backdrop inside it.
    pub border_box: RoundedRect,
    /// Group opacity.
    pub opacity: Opacity,
    /// Transform of the subtree.
    pub transform: Transform,
    /// `filter` functions, applied in order.
    pub filters: Vec<Filter>,
    /// `backdrop-filter` functions, applied in order to what is behind the context.
    pub backdrop_filters: Vec<Filter>,
    /// How the group blends with what is behind it.
    pub blend_mode: BlendMode,
    /// Optional mask.
    pub mask: Option<Mask>,
    /// Isolation.
    pub isolation: Isolation,
}

impl PushStackingContextItem {
    /// A context that changes nothing: opaque, untransformed, unfiltered, with a square border
    /// box over `bounds`.
    #[must_use]
    pub const fn plain(node: NodeId, bounds: Rect) -> Self {
        Self {
            node,
            bounds,
            border_box: RoundedRect::square(bounds),
            opacity: Opacity::OPAQUE,
            transform: Transform::Identity,
            filters: Vec::new(),
            backdrop_filters: Vec::new(),
            blend_mode: BlendMode::Normal,
            mask: None,
            isolation: Isolation::Auto,
        }
    }
}

/// Ends the innermost open stacking context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PopStackingContextItem {
    /// The node that forms the context.
    pub node: NodeId,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opacity_clamps() {
        assert!((Opacity::new(2.0).get() - 1.0).abs() < f32::EPSILON);
        assert!(Opacity::new(-1.0).get().abs() < f32::EPSILON);
        assert!(Opacity::new(f32::NAN).is_opaque());
    }

    #[test]
    fn transform_identity_detection() {
        assert!(Transform::Identity.is_identity());
        assert!(Transform::Affine(Affine2::IDENTITY).is_identity());
        assert!(Transform::Matrix(Matrix3d::IDENTITY).is_identity());
        assert!(!Transform::Affine(Affine2::translate(1.0, 0.0)).is_identity());
    }
}
