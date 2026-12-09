//! The boxes of one element in document CSS pixels, and their rounded corners.

use blitz_dom::Node;
use style::properties::ComputedValues;
use style::values::computed::{BorderCornerRadius, CSSPixelLength};

use crate::domain::geometry::{CornerRadii, Point, Px, Radius, Rect, RoundedRect};

/// Which box of the CSS box model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BoxKind {
    Border,
    Padding,
    Content,
}

/// The border, padding and content boxes of one element with the corner radii of each.
#[derive(Debug, Clone, Copy)]
pub(super) struct BoxGeom {
    pub(super) border: RoundedRect,
    pub(super) padding: RoundedRect,
    pub(super) content: RoundedRect,
}

/// Layout sizes are finite for a resolved document, but a hostile one can still produce
/// infinities, and the domain's values must be finite.
pub(super) const fn finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_xywh(finite(x), finite(y), finite(w).max(0.0), finite(h).max(0.0))
}

fn shrink(r: Radius, dx: f32, dy: f32) -> Radius {
    Radius {
        x: Px((r.x.0 - dx).max(0.0)),
        y: Px((r.y.0 - dy).max(0.0)),
    }
}

fn radii_of(style: &ComputedValues, width: f32, height: f32) -> CornerRadii {
    let b = style.get_border();
    let one = |r: &BorderCornerRadius| Radius {
        x: Px(finite(r.0.width.0.resolve(CSSPixelLength::new(width)).px()).max(0.0)),
        y: Px(finite(r.0.height.0.resolve(CSSPixelLength::new(height)).px()).max(0.0)),
    };
    let mut radii = CornerRadii {
        top_left: one(&b.border_top_left_radius),
        top_right: one(&b.border_top_right_radius),
        bottom_right: one(&b.border_bottom_right_radius),
        bottom_left: one(&b.border_bottom_left_radius),
    };
    // CSS Backgrounds 3 section 5.5: when adjacent radii overlap, every radius shrinks by the
    // same factor.
    let ratio = |room: f32, sum: f32| {
        if sum > room && sum > 0.0 {
            room / sum
        } else {
            1.0
        }
    };
    let factor = [
        ratio(width, radii.top_left.x.0 + radii.top_right.x.0),
        ratio(width, radii.bottom_left.x.0 + radii.bottom_right.x.0),
        ratio(height, radii.top_left.y.0 + radii.bottom_left.y.0),
        ratio(height, radii.top_right.y.0 + radii.bottom_right.y.0),
    ]
    .into_iter()
    .fold(1.0_f32, f32::min);
    if factor < 1.0 {
        let scale = |r: Radius| Radius {
            x: r.x * factor,
            y: r.y * factor,
        };
        radii = CornerRadii {
            top_left: scale(radii.top_left),
            top_right: scale(radii.top_right),
            bottom_right: scale(radii.bottom_right),
            bottom_left: scale(radii.bottom_left),
        };
    }
    radii
}

/// The inner corner radii after an inset of `top`, `right`, `bottom`, `left`.
fn inset_radii(r: CornerRadii, top: f32, right: f32, bottom: f32, left: f32) -> CornerRadii {
    CornerRadii {
        top_left: shrink(r.top_left, left, top),
        top_right: shrink(r.top_right, right, top),
        bottom_right: shrink(r.bottom_right, right, bottom),
        bottom_left: shrink(r.bottom_left, left, bottom),
    }
}

impl BoxGeom {
    /// Three equal square boxes over `rect`: the box of an inline element's runs, which has no
    /// border or padding of its own here.
    pub(super) const fn square(rect: Rect) -> Self {
        let shape = RoundedRect::square(rect);
        Self {
            border: shape,
            padding: shape,
            content: shape,
        }
    }

    /// The boxes of `node` whose border box starts at `origin` (document pixels).
    pub(super) fn of(node: &Node, style: &ComputedValues, origin: Point) -> Self {
        let layout = node.final_layout();
        let (w, h) = (layout.size.width, layout.size.height);
        let (x, y) = (origin.x.0, origin.y.0);
        let (b, p) = (layout.border, layout.padding);
        let outer = radii_of(style, w, h);
        let border = RoundedRect::new(rect(x, y, w, h), outer);
        let padding_radii = inset_radii(outer, b.top, b.right, b.bottom, b.left);
        let padding = RoundedRect::new(
            rect(
                x + b.left,
                y + b.top,
                w - b.left - b.right,
                h - b.top - b.bottom,
            ),
            padding_radii,
        );
        let content = RoundedRect::new(
            rect(
                x + b.left + p.left,
                y + b.top + p.top,
                w - b.left - b.right - p.left - p.right,
                h - b.top - b.bottom - p.top - p.bottom,
            ),
            inset_radii(padding_radii, p.top, p.right, p.bottom, p.left),
        );
        Self {
            border,
            padding,
            content,
        }
    }

    pub(super) const fn get(&self, kind: BoxKind) -> RoundedRect {
        match kind {
            BoxKind::Border => self.border,
            BoxKind::Padding => self.padding,
            BoxKind::Content => self.content,
        }
    }
}

/// The rectangle grown by `d` on every side (shrunk when negative), never below zero size.
pub(super) fn inflate(r: Rect, d: f32) -> Rect {
    rect(
        r.origin.x.0 - d,
        r.origin.y.0 - d,
        r.size.width.0 + 2.0 * d,
        r.size.height.0 + 2.0 * d,
    )
}
