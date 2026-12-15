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
    /// use sparklemotion::domain::geometry::Rect;
    /// use sparklemotion::domain::region::Outset;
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
/// use sparklemotion::domain::geometry::Px;
/// use sparklemotion::domain::region::{Outset, filter_outset};
/// use sparklemotion::domain::stacking::Filter;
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
                color: _,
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

/// The area one primitive paints, in its own coordinate space, before any group effect.
/// `None` for clip and stacking-context markers and for an empty path.
///
/// A box shadow reaches past its box by its blur, spread and offset; a glyph run is estimated
/// from its font size, since the domain does not know the glyphs' outlines.
///
/// ```
/// use sparklemotion::domain::color::Rgba;
/// use sparklemotion::domain::fill::{Fill, FillItem};
/// use sparklemotion::domain::geometry::{Rect, RoundedRect};
/// use sparklemotion::domain::ids::NodeId;
/// use sparklemotion::domain::item::DisplayItem;
/// use sparklemotion::domain::region::item_area;
///
/// let fill = DisplayItem::Fill(FillItem {
///     node: NodeId(1),
///     shape: RoundedRect::square(Rect::from_xywh(1.0, 2.0, 3.0, 4.0)),
///     fill: Fill::Solid(Rgba::BLACK),
/// });
/// assert_eq!(item_area(&fill), Some(Rect::from_xywh(1.0, 2.0, 3.0, 4.0)));
/// ```
#[must_use]
pub fn item_area(item: &DisplayItem) -> Option<Rect> {
    match item {
        DisplayItem::Fill(fill) => Some(fill.shape.rect),
        DisplayItem::Border(border) => Some(border.shape.rect),
        DisplayItem::BoxShadow(shadow) => {
            // The blur is a gaussian of deviation blur / 2 (CSS Backgrounds 3, 7.1.1), which
            // reaches three deviations: one and a half blur radii.
            let reach = shadow.layers.iter().fold(0.0_f32, |reach, layer| {
                let offset = layer.offset_x.get().abs().max(layer.offset_y.get().abs());
                let blur = blur_reach(layer.blur.get() / 2.0);
                reach.max(blur + layer.spread.get().max(0.0) + offset)
            });
            Some(Outset::uniform(reach).grow(shadow.shape.rect))
        }
        DisplayItem::GlyphRun(run) => {
            let size = run.size.get();
            let xs = run.glyphs.iter().map(|g| g.x.get());
            let left = xs.clone().fold(f32::INFINITY, f32::min).min(0.0);
            let right = xs.fold(f32::NEG_INFINITY, f32::max).max(0.0) + size;
            let text = Rect::from_xywh(
                run.origin.x.get() + left,
                run.origin.y.get() - size,
                right - left,
                size * 1.5,
            );
            // A text shadow is the text moved by its offset and blurred with a deviation of
            // half its blur radius, so it reaches three of those past the moved text.
            let outset = run.shadows.iter().fold(Outset::default(), |acc, shadow| {
                let reach = blur_reach(shadow.blur.get() / 2.0);
                let (dx, dy) = (finite(shadow.offset_x.get()), finite(shadow.offset_y.get()));
                Outset {
                    left: acc.left.max(reach - dx),
                    top: acc.top.max(reach - dy),
                    right: acc.right.max(reach + dx),
                    bottom: acc.bottom.max(reach + dy),
                }
            });
            Some(outset.grow(text))
        }
        DisplayItem::Image(image) => Some(image.rect),
        DisplayItem::Path(path) => path.path.bounds(),
        DisplayItem::Slot(slot) => Some(slot.rect),
        DisplayItem::PushClip(_)
        | DisplayItem::PopClip(_)
        | DisplayItem::PushStackingContext(_)
        | DisplayItem::PopStackingContext(_) => None,
    }
}

/// The bounds of a clip shape.
#[must_use]
pub fn clip_bounds(shape: &ClipShape) -> Option<Rect> {
    match shape {
        ClipShape::Rect(rect) => Some(*rect),
        ClipShape::Rounded(rounded) => Some(rounded.rect),
        ClipShape::Path(path) => path.bounds(),
        ClipShape::Text(text) => Some(text.bounds),
    }
}

/// The area a part of a list covers before effects and transforms grow or move it: the clip's
/// bounds when the part is a clip, otherwise the union of its primitives' areas.
///
/// This is the area a raster request is measured from, so it must not depend on anything a
/// cache hit could skip.
#[must_use]
pub fn part_area(part: &[DisplayItem]) -> Option<Rect> {
    if let Some(DisplayItem::PushClip(clip)) = part.first() {
        return clip_bounds(&clip.shape);
    }
    part.iter().filter_map(item_area).reduce(union)
}

/// The area a part of a list paints once clips, filters and 2D transforms are applied, in the
/// coordinate space of the part's first item: what a rasteriser must allocate so nothing is cut.
///
/// A clip bounds what is inside it. A stacking context grows its content by its filters' reach,
/// then maps it through its transform. Under perspective the area is the box around the
/// projected corners, which bounds the projected content because a homography keeps a convex
/// shape convex while every point stays in front of the viewer. Content that reaches behind
/// the viewer keeps its untransformed area; a rasteriser refuses it.
///
/// ```
/// use sparklemotion::domain::color::Rgba;
/// use sparklemotion::domain::fill::{Fill, FillItem};
/// use sparklemotion::domain::geometry::{Px, Rect, RoundedRect};
/// use sparklemotion::domain::ids::NodeId;
/// use sparklemotion::domain::item::DisplayItem;
/// use sparklemotion::domain::region::drawn_area;
/// use sparklemotion::domain::stacking::{Filter, PopStackingContextItem, PushStackingContextItem};
///
/// let square = Rect::from_xywh(0.0, 0.0, 100.0, 100.0);
/// let mut context = PushStackingContextItem::plain(NodeId(1), square);
/// context.filters = vec![Filter::Blur(Px(8.0))];
/// let part = [
///     DisplayItem::PushStackingContext(context),
///     DisplayItem::Fill(FillItem {
///         node: NodeId(1),
///         shape: RoundedRect::square(square),
///         fill: Fill::Solid(Rgba::BLACK),
///     }),
///     DisplayItem::PopStackingContext(PopStackingContextItem { node: NodeId(1) }),
/// ];
/// assert_eq!(drawn_area(&part), Some(Rect::from_xywh(-24.0, -24.0, 148.0, 148.0)));
/// ```
#[must_use]
pub fn drawn_area(part: &[DisplayItem]) -> Option<Rect> {
    enum Scope {
        Clip(Option<Rect>),
        Context(Outset, Option<Matrix3d>),
    }
    let mut stack: Vec<(Scope, Option<Rect>)> = Vec::new();
    let mut root: Option<Rect> = None;
    let add = |acc: &mut Option<Rect>, area: Option<Rect>| {
        if let Some(area) = area {
            *acc = Some(acc.map_or(area, |a| union(a, area)));
        }
    };
    for item in part {
        match item {
            DisplayItem::PushClip(clip) => {
                stack.push((Scope::Clip(clip_bounds(&clip.shape)), None));
            }
            DisplayItem::PushStackingContext(context) => {
                let outset = filter_outset(&context.filters);
                let transform = match context.transform {
                    Transform::Identity => None,
                    Transform::Affine(t) => Some(Matrix3d::from_affine(t)),
                    Transform::Matrix(m) => Some(m),
                };
                stack.push((Scope::Context(outset, transform), None));
            }
            DisplayItem::PopClip(_) | DisplayItem::PopStackingContext(_) => {
                let Some((scope, inside)) = stack.pop() else {
                    continue;
                };
                let area = match scope {
                    Scope::Clip(bounds) => {
                        inside.and_then(|a| bounds.map_or(Some(a), |b| a.intersect(b)))
                    }
                    Scope::Context(outset, transform) => inside.map(|a| {
                        let grown = outset.grow(a);
                        transform.map_or(grown, |t| mapped(t, grown))
                    }),
                };
                let target = stack.last_mut().map_or(&mut root, |(_, acc)| acc);
                add(target, area);
            }
            DisplayItem::Fill(_)
            | DisplayItem::Border(_)
            | DisplayItem::BoxShadow(_)
            | DisplayItem::GlyphRun(_)
            | DisplayItem::Image(_)
            | DisplayItem::Path(_) => {
                let target = stack.last_mut().map_or(&mut root, |(_, acc)| acc);
                add(target, item_area(item));
            }
            // A view is painted natively, never into the raster, so it adds nothing here.
            DisplayItem::Slot(_) => {}
        }
    }
    root
}

/// The box around `rect` mapped through `t`; `rect` itself when a corner lands behind the
/// viewer.
fn mapped(transform: Matrix3d, rect: Rect) -> Rect {
    let (left, top) = (rect.origin.x.get(), rect.origin.y.get());
    let (right, bottom) = (rect.right().get(), rect.bottom().get());
    let projected = [(left, top), (right, top), (right, bottom), (left, bottom)]
        .map(|(x, y)| transform.project(Point::new(Px(x), Px(y))));
    let [Some(first), Some(second), Some(third), Some(fourth)] = projected else {
        return rect;
    };
    let corners = [first, second, third, fourth];
    let xs = corners.map(|p| p.x.get());
    let ys = corners.map(|p| p.y.get());
    let min = |v: [f32; 4]| v.into_iter().fold(f32::INFINITY, f32::min);
    let max = |v: [f32; 4]| v.into_iter().fold(f32::NEG_INFINITY, f32::max);
    Rect::from_xywh(min(xs), min(ys), max(xs) - min(xs), max(ys) - min(ys))
}

/// The smallest rectangle holding both.
#[must_use]
pub fn union(a: Rect, b: Rect) -> Rect {
    let left = a.origin.x.get().min(b.origin.x.get());
    let top = a.origin.y.get().min(b.origin.y.get());
    let right = a.right().get().max(b.right().get());
    let bottom = a.bottom().get().max(b.bottom().get());
    Rect::from_xywh(left, top, right - left, bottom - top)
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
                ClipShape::Text(t) => ClipShape::Text(crate::domain::clip::TextClip {
                    runs: t
                        .runs
                        .iter()
                        .map(|run| {
                            let mut run = run.clone();
                            run.origin = point(run.origin);
                            run
                        })
                        .collect(),
                    bounds: rect(t.bounds),
                }),
            };
            DisplayItem::PushClip(i)
        }
        DisplayItem::PushStackingContext(i) => {
            DisplayItem::PushStackingContext(translated_context(i, dx, dy, rect))
        }
        DisplayItem::Slot(i) => {
            let mut i = i.clone();
            i.rect = rect(i.rect);
            DisplayItem::Slot(i)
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
    i.border_box = RoundedRect::new(rect(i.border_box.rect), i.border_box.radii);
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

    fn square(x: f32, y: f32, side: f32) -> DisplayItem {
        DisplayItem::Fill(FillItem {
            node: NodeId(1),
            shape: RoundedRect::square(Rect::from_xywh(x, y, side, side)),
            fill: Fill::Solid(Rgba::BLACK),
        })
    }

    #[test]
    fn a_part_covers_the_union_of_its_primitives_or_its_clip() {
        use crate::domain::clip::{PopClipItem, PushClipItem};

        assert_eq!(
            part_area(&[square(0.0, 0.0, 10.0), square(30.0, 0.0, 10.0)]),
            Some(Rect::from_xywh(0.0, 0.0, 40.0, 10.0))
        );
        let clip = DisplayItem::PushClip(PushClipItem {
            node: NodeId(1),
            shape: ClipShape::Rect(Rect::from_xywh(0.0, 0.0, 5.0, 5.0)),
        });
        let pop = DisplayItem::PopClip(PopClipItem { node: NodeId(1) });
        let part = [clip, square(0.0, 0.0, 10.0), pop];
        assert_eq!(part_area(&part), Some(Rect::from_xywh(0.0, 0.0, 5.0, 5.0)));
        assert_eq!(drawn_area(&part), Some(Rect::from_xywh(0.0, 0.0, 5.0, 5.0)));
    }

    #[test]
    fn the_drawn_area_follows_a_transform_and_its_filters() {
        let pop = DisplayItem::PopStackingContext(super::super::stacking::PopStackingContextItem {
            node: NodeId(2),
        });
        // A 1.2x scale about the centre of a 24 px square grows it by 2.4 px on each side.
        let mut context =
            PushStackingContextItem::plain(NodeId(2), Rect::from_xywh(0.0, 0.0, 24.0, 24.0));
        context.transform = Transform::Affine(Affine2 {
            a: 1.2,
            d: 1.2,
            e: -2.4,
            f: -2.4,
            ..Affine2::IDENTITY
        });
        let part = [
            DisplayItem::PushStackingContext(context.clone()),
            square(0.0, 0.0, 24.0),
            pop.clone(),
        ];
        let area = drawn_area(&part).map(|r| {
            [
                r.origin.x.get(),
                r.origin.y.get(),
                r.size.width.get(),
                r.size.height.get(),
            ]
        });
        let Some([x, y, w, h]) = area else {
            panic!("an area");
        };
        assert!((x + 2.4).abs() < 1e-4 && (y + 2.4).abs() < 1e-4);
        assert!((w - 28.8).abs() < 1e-4 && (h - 28.8).abs() < 1e-4);

        // The blur grows the content first, then the scale maps the grown box.
        context.filters = vec![Filter::Blur(Px(1.0))];
        let part = [
            DisplayItem::PushStackingContext(context),
            square(0.0, 0.0, 24.0),
            pop,
        ];
        let Some(blurred) = drawn_area(&part) else {
            panic!("an area");
        };
        assert!(
            (blurred.size.width.get() - 36.0).abs() < 1e-3,
            "(24 + 2 * 3) * 1.2"
        );
    }

    #[test]
    fn an_empty_part_draws_nothing() {
        assert_eq!(drawn_area(&[]), None);
        assert_eq!(part_area(&[]), None);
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
