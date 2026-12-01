//! Borders: per-side widths, styles, and colours.

use super::color::Rgba;
use super::geometry::{Px, RoundedRect};
use super::ids::NodeId;

/// A CSS `border-style`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum BorderStyle {
    /// No border is drawn and the width is zero.
    None,
    /// No border is drawn but the width is kept.
    Hidden,
    /// A solid line.
    Solid,
    /// A dashed line.
    Dashed,
    /// A dotted line.
    Dotted,
    /// Two parallel lines.
    Double,
    /// An engraved bevel.
    Groove,
    /// An embossed bevel.
    Ridge,
    /// A sunken box.
    Inset,
    /// A raised box.
    Outset,
}

impl BorderStyle {
    /// True when the style paints nothing.
    #[must_use]
    pub const fn is_invisible(self) -> bool {
        matches!(self, Self::None | Self::Hidden)
    }
}

/// One side of a border.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BorderSide {
    /// Line width.
    pub width: Px,
    /// Line style.
    pub style: BorderStyle,
    /// Line colour.
    pub color: Rgba,
}

impl BorderSide {
    /// A side that paints nothing.
    pub const NONE: Self = Self {
        width: Px::ZERO,
        style: BorderStyle::None,
        color: Rgba::TRANSPARENT,
    };

    /// True when the side paints something: a visible style and a positive width.
    #[must_use]
    pub fn is_visible(&self) -> bool {
        !self.style.is_invisible() && self.width.get() > 0.0
    }
}

/// A border around a rounded rectangle.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BorderItem {
    /// The node this item was built from.
    pub node: NodeId,
    /// The border box, with its outer corner radii.
    pub shape: RoundedRect,
    /// Top side.
    pub top: BorderSide,
    /// Right side.
    pub right: BorderSide,
    /// Bottom side.
    pub bottom: BorderSide,
    /// Left side.
    pub left: BorderSide,
}

impl BorderItem {
    /// The four sides, top first, clockwise.
    #[must_use]
    pub const fn sides(&self) -> [&BorderSide; 4] {
        [&self.top, &self.right, &self.bottom, &self.left]
    }

    /// The sides that paint something.
    pub fn visible_sides(&self) -> impl Iterator<Item = &BorderSide> {
        self.sides().into_iter().filter(|s| s.is_visible())
    }

    /// True when every visible side has the same colour.
    #[must_use]
    pub fn has_uniform_color(&self) -> bool {
        let mut sides = self.visible_sides();
        sides
            .next()
            .is_none_or(|first| sides.all(|s| s.color == first.color))
    }

    /// True when every visible side has the same style.
    #[must_use]
    pub fn has_uniform_style(&self) -> bool {
        let mut sides = self.visible_sides();
        sides
            .next()
            .is_none_or(|first| sides.all(|s| s.style == first.style))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side(style: BorderStyle, width: f32, color: Rgba) -> BorderSide {
        BorderSide {
            width: Px(width),
            style,
            color,
        }
    }

    fn item(top: BorderSide, right: BorderSide) -> BorderItem {
        BorderItem {
            node: NodeId(1),
            shape: RoundedRect::default(),
            top,
            right,
            bottom: top,
            left: right,
        }
    }

    #[test]
    fn invisible_sides_do_not_break_uniformity() {
        let red = Rgba::srgb(1.0, 0.0, 0.0, 1.0);
        let b = item(side(BorderStyle::Solid, 2.0, red), BorderSide::NONE);
        assert!(b.has_uniform_color());
        assert!(b.has_uniform_style());
        assert_eq!(b.visible_sides().count(), 2);
    }

    #[test]
    fn differing_colours_and_styles_are_detected() {
        let red = Rgba::srgb(1.0, 0.0, 0.0, 1.0);
        let b = item(
            side(BorderStyle::Solid, 2.0, red),
            side(BorderStyle::Dashed, 2.0, Rgba::BLACK),
        );
        assert!(!b.has_uniform_color());
        assert!(!b.has_uniform_style());
    }

    #[test]
    fn zero_width_is_invisible() {
        assert!(!side(BorderStyle::Solid, 0.0, Rgba::BLACK).is_visible());
    }
}
