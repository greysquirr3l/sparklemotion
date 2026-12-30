//! How far the content of a scroll container reaches, which is what its scroll range is taken
//! from.
//!
//! Blitz's `scrollable_overflow` is the area every descendant covers, whatever clips it on the
//! way. That is right for the bounds of a paint group, and wrong for a scroll range: a
//! descendant that clips its content, or scrolls it, adds its own border box to the scrollable
//! overflow of the containers around it and nothing beyond that box (CSS Overflow 3, §2.2).

use blitz_dom::{Node, NodeId};
use style::properties::ComputedValues;
use style::values::computed::{Contain, Overflow};
use style::values::specified::box_::{DisplayInside, DisplayOutside};

use crate::adapters::secondary::engine::query::css_transform;
use crate::domain::geometry::{Point, Px, Size};
use crate::domain::transform::Affine2;

use super::Ctx;
use super::geometry::finite;

/// True when the element clips its content at its own box: by its `overflow`, by paint
/// containment, or because it is a text input. The root does not, because its overflow is the
/// viewport's.
pub(super) fn clips_content(ctx: &Ctx<'_>, node: &Node, style: &ComputedValues) -> bool {
    if ctx.doc.try_root_element().is_some_and(|r| r.id == node.id) {
        return false;
    }
    let b = style.get_box();
    let display = style.clone_display();
    let clips = |o: Overflow| !matches!(o, Overflow::Visible);
    let contain_paint = b.clone_contain().contains(Contain::PAINT)
        && !display.is_inline_flow()
        && !(display.outside() == DisplayOutside::InternalTable
            && display.inside() != DisplayInside::TableCell);
    clips(b.overflow_x)
        || clips(b.overflow_y)
        || contain_paint
        || node
            .element_data()
            .is_some_and(|e| e.text_input_data().is_some())
}

/// An area by its edges, in CSS pixels from the container's border-box origin.
#[derive(Debug, Clone, Copy)]
struct Area {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Area {
    /// The border box of `node`, from its own origin.
    fn border_box(node: &Node) -> Self {
        let size = node.final_layout().size;
        Self {
            left: 0.0,
            top: 0.0,
            right: finite(size.width),
            bottom: finite(size.height),
        }
    }

    /// Everything the descendants of `node` cover, clipped or not, from its own origin.
    fn unclipped(node: &Node, scale: f64) -> Self {
        let overflow = *node.scrollable_overflow();
        #[expect(clippy::cast_possible_truncation, reason = "layout values fit f32")]
        let css = |v: f64| finite((v / scale) as f32);
        Self {
            left: css(overflow.x0),
            top: css(overflow.y0),
            right: css(overflow.x1),
            bottom: css(overflow.y1),
        }
    }

    /// The smallest upright area around this one after `map`.
    fn mapped(self, map: Affine2) -> Self {
        let first = map.apply(Point::new(Px(self.left), Px(self.top)));
        [
            (self.right, self.top),
            (self.left, self.bottom),
            (self.right, self.bottom),
        ]
        .into_iter()
        .map(|(x, y)| map.apply(Point::new(Px(x), Px(y))))
        .fold(
            Self {
                left: first.x.0,
                top: first.y.0,
                right: first.x.0,
                bottom: first.y.0,
            },
            |area, p| Self {
                left: area.left.min(p.x.0),
                top: area.top.min(p.y.0),
                right: area.right.max(p.x.0),
                bottom: area.bottom.max(p.y.0),
            },
        )
    }

    const fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    fn holds(self, other: Self) -> bool {
        self.left <= other.left
            && self.top <= other.top
            && self.right >= other.right
            && self.bottom >= other.bottom
    }
}

/// Lists the boxes laid out against `node`, each with `map`, which takes `node`'s own
/// coordinates to the container's: its in-flow children, its pseudo-elements, and the
/// out-of-flow boxes it is the containing block of. An out-of-flow box is listed by its
/// containing block and not by its parent, so one that escapes a clip is still counted.
fn list_children(ctx: &Ctx<'_>, node: &Node, map: Affine2, out: &mut Vec<(NodeId, Affine2)>) {
    let in_flow = |id: &NodeId| ctx.doc.get_node(*id).is_some_and(|n| !n.is_out_of_flow());
    if let Some(children) = node.layout_children.borrow().as_ref() {
        out.extend(children.iter().copied().filter(in_flow).map(|id| (id, map)));
    }
    let pseudos = [node.before(), node.after()].into_iter().flatten();
    out.extend(pseudos.filter(in_flow).map(|id| (id, map)));
    out.extend(node.hoisted_children.borrow().iter().map(|id| (*id, map)));
}

/// The size of the content `container` can scroll to, its own border box included.
///
/// The walk goes into a box only when what is inside it reaches past the area found so far, so
/// a page whose content fits its boxes costs one look at each child of the container.
pub(super) fn content_size(ctx: &Ctx<'_>, container: &Node) -> Size {
    let scale = f64::from(ctx.scale.max(f32::MIN_POSITIVE));
    let mut area = Area::border_box(container);
    let mut pending = Vec::new();
    list_children(ctx, container, Affine2::IDENTITY, &mut pending);
    while let Some((id, parent)) = pending.pop() {
        let Some(node) = ctx.doc.get_node(id) else {
            continue;
        };
        let location = node.final_layout().location;
        let map = css_transform(node)
            .unwrap_or(Affine2::IDENTITY)
            .then(Affine2::translate(finite(location.x), finite(location.y)))
            .then(parent);
        if area.holds(Area::unclipped(node, scale).mapped(map)) {
            continue;
        }
        area = area.union(Area::border_box(node).mapped(map));
        if node
            .primary_styles()
            .is_some_and(|style| clips_content(ctx, node, &style))
        {
            continue;
        }
        list_children(ctx, node, map, &mut pending);
    }
    Size::new(
        Px(finite(area.right - area.left)),
        Px(finite(area.bottom - area.top)),
    )
}
