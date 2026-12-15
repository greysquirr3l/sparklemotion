//! Borders: per-side widths, styles, and colours.

use super::color::Rgba;
use super::geometry::{Point, Px, RoundedRect};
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

/// One side of a border, as the shape CSS draws it: the outer edge of the side on the border
/// box, the inner edge on the content box, and the two mitre lines that join them to the
/// neighbouring sides.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BorderTrapezoid {
    /// The corners in order around the shape.
    pub corners: [Point; 4],
    /// The side this shape belongs to.
    pub side: BorderSide,
}

/// The trapezoids a border is drawn as, one per visible solid side.
///
/// CSS mitres the corners of a border: the line from the outer corner of the border box to the
/// inner corner of the content box divides the two neighbouring sides. Drawing the sides as
/// four trapezoids that share those lines is what CSS does, and it is what a border with
/// different colours per side needs, because one quad carries one colour.
///
/// The border box must have square corners; a rounded border has no mitre lines to draw, and
/// the function returns nothing for it.
///
/// ```
/// use sparklemotion::domain::border::{BorderItem, BorderSide, BorderStyle, mitre_trapezoids};
/// use sparklemotion::domain::color::Rgba;
/// use sparklemotion::domain::geometry::{Px, Rect, RoundedRect};
/// use sparklemotion::domain::ids::NodeId;
///
/// let side = |color: Rgba| BorderSide { width: Px(2.0), style: BorderStyle::Solid, color };
/// let border = BorderItem {
///     node: NodeId(1),
///     shape: RoundedRect::square(Rect::from_xywh(0.0, 0.0, 10.0, 10.0)),
///     top: side(Rgba::BLACK),
///     right: side(Rgba::srgb(1.0, 1.0, 1.0, 1.0)),
///     bottom: side(Rgba::BLACK),
///     left: side(Rgba::BLACK),
/// };
/// let trapezoids = mitre_trapezoids(&border);
/// assert_eq!(trapezoids.len(), 4);
/// assert_eq!(trapezoids[0].corners[0], sparklemotion::domain::geometry::Point::new(Px(0.0), Px(0.0)));
/// ```
#[must_use]
pub fn mitre_trapezoids(border: &BorderItem) -> Vec<BorderTrapezoid> {
    if !border.shape.radii.is_zero() {
        return Vec::new();
    }
    let rect = border.shape.rect;
    let width = |side: &BorderSide| {
        if side.is_visible() {
            side.width.get()
        } else {
            0.0
        }
    };
    let (x0, y0) = (rect.origin.x.get(), rect.origin.y.get());
    let (x1, y1) = (rect.right().get(), rect.bottom().get());
    let (top, right, bottom, left) = (
        width(&border.top),
        width(&border.right),
        width(&border.bottom),
        width(&border.left),
    );
    // The content box: the border box inset by each side's own width.
    let (ix0, iy0) = (x0 + left, y0 + top);
    let (ix1, iy1) = (x1 - right, y1 - bottom);
    let point = |x: f32, y: f32| Point::new(Px(x), Px(y));
    let mut trapezoids = Vec::with_capacity(4);
    let sides = [border.top, border.right, border.bottom, border.left];
    for (index, side) in sides.into_iter().enumerate() {
        if !side.is_visible() || side.style != BorderStyle::Solid {
            continue;
        }
        let corners = match index {
            0 => [
                point(x0, y0),
                point(x1, y0),
                point(ix1, iy0),
                point(ix0, iy0),
            ],
            1 => [
                point(x1, y0),
                point(x1, y1),
                point(ix1, iy1),
                point(ix1, iy0),
            ],
            2 => [
                point(x1, y1),
                point(x0, y1),
                point(ix0, iy1),
                point(ix1, iy1),
            ],
            _ => [
                point(x0, y1),
                point(x0, y0),
                point(ix0, iy0),
                point(ix0, iy1),
            ],
        };
        trapezoids.push(BorderTrapezoid { corners, side });
    }
    trapezoids
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::geometry::{CornerRadii, Radius, Rect};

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

    #[test]
    fn the_sides_are_mitred_at_the_corners() {
        let red = Rgba::srgb(1.0, 0.0, 0.0, 1.0);
        let mut border = item(
            side(BorderStyle::Solid, 4.0, red),
            side(BorderStyle::Solid, 1.0, Rgba::BLACK),
        );
        border.shape = RoundedRect::square(Rect::from_xywh(0.0, 0.0, 10.0, 10.0));
        border.bottom = side(BorderStyle::Solid, 4.0, red);
        border.left = side(BorderStyle::Solid, 1.0, Rgba::BLACK);
        let trapezoids = mitre_trapezoids(&border);
        assert_eq!(trapezoids.len(), 4);
        let top = trapezoids[0].corners;
        assert_eq!(top[0], Point::new(Px(0.0), Px(0.0)));
        assert_eq!(top[1], Point::new(Px(10.0), Px(0.0)));
        assert_eq!(
            top[2],
            Point::new(Px(9.0), Px(4.0)),
            "the right mitre leans in by the right width"
        );
        assert_eq!(top[3], Point::new(Px(1.0), Px(4.0)));
        let right = trapezoids[1].corners;
        assert_eq!(right[0], Point::new(Px(10.0), Px(0.0)));
        assert_eq!(right[2], Point::new(Px(9.0), Px(6.0)));
    }

    #[test]
    fn a_rounded_border_has_no_mitre_lines() {
        let mut border = item(side(BorderStyle::Solid, 2.0, Rgba::BLACK), BorderSide::NONE);
        border.shape = RoundedRect::new(
            Rect::from_xywh(0.0, 0.0, 10.0, 10.0),
            CornerRadii::uniform(Radius::circular(Px(2.0))),
        );
        assert_eq!(mitre_trapezoids(&border), Vec::new());
    }

    #[test]
    fn a_dashed_side_is_not_a_trapezoid() {
        let mut border = item(
            side(BorderStyle::Dashed, 2.0, Rgba::BLACK),
            BorderSide::NONE,
        );
        border.shape = RoundedRect::square(Rect::from_xywh(0.0, 0.0, 10.0, 10.0));
        assert_eq!(mitre_trapezoids(&border), Vec::new());
    }
}
