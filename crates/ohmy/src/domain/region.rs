//! Where a part of a display list lands: how far filters reach past their content, and moving
//! items by a translation.
//!
//! A rasteriser sizes its buffer from these. Without the filter reach a blurred box or a drop
//! shadow is cut off at the element's edge; with translation factored out, a raster cached for an
//! element can be reused when only its position changed.

use super::clip::ClipShape;
use super::geometry::{Point, Px, Rect, RoundedRect};
use super::item::DisplayItem;
use super::path::{Path, PathCommand};
use super::stacking::{Filter, PushStackingContextItem, Transform};
use super::transform::{Affine2, Matrix3d};

/// How far an effect's output reaches past each side of its input, in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Outset {
    /// Reach past the left edge.
    pub left: f32,
    /// Reach past the top edge.
    pub top: f32,
    /// Reach past the right edge.
    pub right: f32,
    /// Reach past the bottom edge.
    pub bottom: f32,
}

impl Outset {
    /// The same reach on every side.
    #[must_use]
    pub const fn uniform(reach: f32) -> Self {
        Self {
            left: reach,
            top: reach,
            right: reach,
            bottom: reach,
        }
    }

    /// `rect` grown by this reach.
    ///
    /// ```
    /// use ohmy::domain::geometry::Rect;
    /// use ohmy::domain::region::Outset;
    ///
    /// let grown = Outset::uniform(24.0).grow(Rect::from_xywh(0.0, 0.0, 100.0, 100.0));
    /// assert_eq!(grown, Rect::from_xywh(-24.0, -24.0, 148.0, 148.0));
    /// ```
    #[must_use]
    pub fn grow(self, rect: Rect) -> Rect {
        Rect::from_xywh(
            rect.origin.x.get() - self.left,
            rect.origin.y.get() - self.top,
            rect.size.width.get() + self.left + self.right,
            rect.size.height.get() + self.top + self.bottom,
        )
    }
}

/// How far a gaussian of standard deviation `sigma` visibly spreads: three deviations hold all
/// but 0.3% of its weight.
fn blur_reach(sigma: f32) -> f32 {
    if sigma.is_finite() {
        (sigma * 3.0).max(0.0)
    } else {
        0.0
    }
}

/// How far a `filter` list reaches past its content.
///
/// The functions apply in order: a blur grows what came before it by three deviations, a drop
/// shadow adds a copy moved by its offset and grown by its blur, and the colour functions reach
/// nowhere.
///
/// ```
/// use ohmy::domain::geometry::Px;
/// use ohmy::domain::region::{Outset, filter_outset};
/// use ohmy::domain::stacking::Filter;
///
/// assert_eq!(filter_outset(&[Filter::Blur(Px(8.0))]), Outset::uniform(24.0));
/// ```
#[must_use]
pub fn filter_outset(filters: &[Filter]) -> Outset {
    filters
        .iter()
        .fold(Outset::default(), |acc, filter| match filter {
            Filter::Blur(sigma) => {
                let reach = blur_reach(sigma.get());
                Outset {
                    left: acc.left + reach,
                    top: acc.top + reach,
                    right: acc.right + reach,
                    bottom: acc.bottom + reach,
                }
            }
            Filter::DropShadow {
                offset_x,
                offset_y,
                blur,
                ..
            } => {
                let reach = blur_reach(blur.get());
                let (dx, dy) = (finite(offset_x.get()), finite(offset_y.get()));
                Outset {
                    left: acc.left.max(acc.left + reach - dx),
                    top: acc.top.max(acc.top + reach - dy),
                    right: acc.right.max(acc.right + reach + dx),
                    bottom: acc.bottom.max(acc.bottom + reach + dy),
                }
            }
            Filter::Brightness(_)
            | Filter::Contrast(_)
            | Filter::Grayscale(_)
            | Filter::HueRotate(_)
            | Filter::Invert(_)
            | Filter::Opacity(_)
            | Filter::Saturate(_)
            | Filter::Sepia(_) => acc,
        })
}

const fn finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

/// `item` moved by `(dx, dy)`.
///
/// Positions relative to an item's own box (gradient centres, glyph offsets, decorations) stay
/// as they are; a stacking context's transform, which is in document space, is conjugated so the
/// moved content transforms to the moved place.
#[must_use]
pub fn translated(item: &DisplayItem, dx: f32, dy: f32) -> DisplayItem {
    let rect = |r: Rect| {
        Rect::from_xywh(
            r.origin.x.get() + dx,
            r.origin.y.get() + dy,
            r.size.width.get(),
            r.size.height.get(),
        )
    };
    let rounded = |r: RoundedRect| RoundedRect::new(rect(r.rect), r.radii);
    let point = |p: Point| Point::new(Px(p.x.get() + dx), Px(p.y.get() + dy));
    let path = |p: &Path| Path {
        commands: p
            .commands
            .iter()
            .map(|c| match c {
                PathCommand::MoveTo(a) => PathCommand::MoveTo(point(*a)),
                PathCommand::LineTo(a) => PathCommand::LineTo(point(*a)),
                PathCommand::QuadTo(a, b) => PathCommand::QuadTo(point(*a), point(*b)),
                PathCommand::CubicTo(a, b, c) => {
                    PathCommand::CubicTo(point(*a), point(*b), point(*c))
                }
                PathCommand::Close => PathCommand::Close,
            })
            .collect(),
    };
    match item {
        DisplayItem::Fill(i) => {
            let mut i = i.clone();
            i.shape = rounded(i.shape);
            DisplayItem::Fill(i)
        }
        DisplayItem::Border(i) => {
            let mut i = i.clone();
            i.shape = rounded(i.shape);
            DisplayItem::Border(i)
        }
        DisplayItem::BoxShadow(i) => {
            let mut i = i.clone();
            i.shape = rounded(i.shape);
            DisplayItem::BoxShadow(i)
        }
        DisplayItem::GlyphRun(i) => {
            let mut i = i.clone();
            i.origin = point(i.origin);
            DisplayItem::GlyphRun(i)
        }
        DisplayItem::Image(i) => {
            let mut i = i.clone();
            i.rect = rect(i.rect);
            DisplayItem::Image(i)
        }
        DisplayItem::Path(i) => {
            let mut i = i.clone();
            i.path = path(&i.path);
            DisplayItem::Path(i)
        }
        DisplayItem::PushClip(i) => {
            let mut i = i.clone();
            i.shape = match &i.shape {
                ClipShape::Rect(r) => ClipShape::Rect(rect(*r)),
                ClipShape::Rounded(r) => ClipShape::Rounded(rounded(*r)),
                ClipShape::Path(p) => ClipShape::Path(path(p)),
            };
            DisplayItem::PushClip(i)
        }
        DisplayItem::PushStackingContext(i) => {
            DisplayItem::PushStackingContext(translated_context(i, dx, dy, rect))
        }
        DisplayItem::PopClip(_) | DisplayItem::PopStackingContext(_) => item.clone(),
    }
}

fn translated_context(
    item: &PushStackingContextItem,
    dx: f32,
    dy: f32,
    rect: impl Fn(Rect) -> Rect,
) -> PushStackingContextItem {
    let mut i = item.clone();
    i.bounds = rect(i.bounds);
    if let Some(mask) = &mut i.mask {
        mask.rect = rect(mask.rect);
    }
    // T' = move(d) after T after move(-d), so T'(p + d) = T(p) + d.
    let back = Affine2::translate(-dx, -dy);
    let forth = Affine2::translate(dx, dy);
    i.transform = match i.transform {
        Transform::Identity => Transform::Identity,
        Transform::Affine(t) => Transform::Affine(back.then(t).then(forth)),
        Transform::Matrix(m) => Transform::Matrix(
            Matrix3d::from_affine(back)
                .then(&m)
                .then(&Matrix3d::from_affine(forth)),
        ),
    };
    i
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::color::Rgba;
    use crate::domain::fill::{Fill, FillItem};
    use crate::domain::ids::NodeId;

    #[test]
    fn an_outset_grows_a_rect_on_every_side() {
        let grown = Outset::uniform(2.0).grow(Rect::from_xywh(0.0, 0.0, 1.0, 1.0));
        assert_eq!(grown, Rect::from_xywh(-2.0, -2.0, 5.0, 5.0));
    }

    #[test]
    fn blur_and_drop_shadow_reach_past_the_content() {
        assert_eq!(filter_outset(&[]), Outset::default());
        assert_eq!(filter_outset(&[Filter::Grayscale(1.0)]), Outset::default());
        let shadow = Filter::DropShadow {
            offset_x: Px(20.0),
            offset_y: Px(0.0),
            blur: Px(2.0),
            color: Rgba::BLACK,
        };
        let reach = filter_outset(&[shadow]);
        assert_eq!(reach.right, 26.0, "offset plus three deviations");
        assert_eq!(reach.left, 0.0, "the shadow is entirely to the right");
        let chain = filter_outset(&[Filter::Blur(Px(2.0)), shadow]);
        assert_eq!(chain.left, 6.0, "the blur still reaches left");
        assert_eq!(
            chain.right, 32.0,
            "the shadow of the blurred content reaches further"
        );
        assert_eq!(
            filter_outset(&[Filter::Blur(Px(f32::NAN))]),
            Outset::default()
        );
    }

    #[test]
    fn translation_moves_geometry_and_conjugates_transforms() {
        let fill = DisplayItem::Fill(FillItem {
            node: NodeId(1),
            shape: RoundedRect::square(Rect::from_xywh(1.0, 2.0, 3.0, 4.0)),
            fill: Fill::Solid(Rgba::BLACK),
        });
        let DisplayItem::Fill(moved) = translated(&fill, 10.0, 20.0) else {
            panic!("still a fill");
        };
        assert_eq!(moved.shape.rect, Rect::from_xywh(11.0, 22.0, 3.0, 4.0));

        // A 2x scale about (10, 10) moved by (5, 0) is a 2x scale about (15, 10).
        let about = Affine2::translate(-10.0, -10.0)
            .then(Affine2::scale(2.0, 2.0))
            .then(Affine2::translate(10.0, 10.0));
        let mut context =
            PushStackingContextItem::plain(NodeId(2), Rect::from_xywh(0.0, 0.0, 20.0, 20.0));
        context.transform = Transform::Affine(about);
        let DisplayItem::PushStackingContext(moved) =
            translated(&DisplayItem::PushStackingContext(context), 5.0, 0.0)
        else {
            panic!("still a context");
        };
        let Transform::Affine(t) = moved.transform else {
            panic!("still affine");
        };
        let fixed = t.apply(Point::new(Px(15.0), Px(10.0)));
        assert!((fixed.x.get() - 15.0).abs() < 1e-4 && (fixed.y.get() - 10.0).abs() < 1e-4);
        assert_eq!(moved.bounds, Rect::from_xywh(5.0, 0.0, 20.0, 20.0));
    }
}
