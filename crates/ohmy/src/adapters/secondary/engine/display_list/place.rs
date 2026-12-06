//! Where an element's items go: its position, its spatial node and its clips.
//!
//! An element's place comes from its containing block, not from where the walk visits it, so a
//! box painted inside a stacking context that is not its containing block still sits on its
//! containing block's spatial node and clips. Positions are in unscrolled document coordinates:
//! scroll frames move content at paint time, so a scroll changes the spatial table only.
//!
//! The context of each element is computed once and memoised; asking for one computes the
//! missing containing blocks above it first, top down, with an explicit list rather than
//! recursion.

use blitz_dom::{Node, NodeId};
use style::computed_values::position::T as Position;
use style::properties::ComputedValues;
use style::values::computed::{Contain, Length, Overflow};
use style::values::generics::position::GenericInset;
use style::values::specified::box_::{DisplayInside, DisplayOutside};

use crate::adapters::secondary::engine::query::domain_id;
use crate::domain::clip::ClipShape;
use crate::domain::geometry::{Point, Px, Rect, Size};
use crate::domain::spatial::{Place, SpatialId, SpatialKind, StickyInsets};

use super::Ctx;
use super::effects;
use super::geometry::{BoxGeom, finite};

/// The places of one element.
#[derive(Debug, Clone, Copy)]
pub(super) struct NodeCtx {
    /// The border-box origin, in unscrolled document coordinates.
    pub(super) origin: Point,
    /// Where the element's stacking context sits.
    pub(super) group: Place,
    /// Where the element's own items sit: inside its sticky and reference frames.
    pub(super) own: Place,
    /// Where its content and its in-flow children sit: inside its overflow clip and scroll
    /// frame.
    pub(super) children: Place,
}

const fn clips(o: Overflow) -> bool {
    !matches!(o, Overflow::Visible)
}

const fn scrolls(o: Overflow) -> bool {
    matches!(o, Overflow::Scroll | Overflow::Auto)
}

/// The overflow clip of an element that clips (or is a text input), and its scroll frame when
/// it scrolls or was scrolled.
struct Overflowing {
    shape: ClipShape,
    scroll: Option<(Size, Point)>,
}

fn overflow(
    ctx: &Ctx<'_>,
    node: &Node,
    style: &ComputedValues,
    geom: &BoxGeom,
) -> Option<Overflowing> {
    let b = style.get_box();
    let display = style.clone_display();
    let is_root = ctx.doc.try_root_element().is_some_and(|r| r.id == node.id);
    let is_text_input = node
        .element_data()
        .is_some_and(|e| e.text_input_data().is_some());
    let contain_paint = b.clone_contain().contains(Contain::PAINT)
        && !display.is_inline_flow()
        && !(display.outside() == DisplayOutside::InternalTable
            && display.inside() != DisplayInside::TableCell);
    let clipping =
        !is_root && (clips(b.overflow_x) || clips(b.overflow_y) || contain_paint || is_text_input);
    if !clipping {
        return None;
    }
    let shape = if is_text_input {
        geom.content
    } else {
        geom.padding
    };
    let scroll = *node.scroll_offset();
    #[expect(clippy::cast_possible_truncation, reason = "layout values fit f32")]
    let (sx, sy) = (finite(scroll.x as f32), finite(scroll.y as f32));
    let overflow = node.scrollable_overflow();
    let scale = f64::from(ctx.scale.max(f32::MIN_POSITIVE));
    #[expect(clippy::cast_possible_truncation, reason = "layout values fit f32")]
    let content = Size::new(
        Px(finite((overflow.width() / scale) as f32)),
        Px(finite((overflow.height() / scale) as f32)),
    );
    let scrolled = sx != 0.0 || sy != 0.0;
    Some(Overflowing {
        shape: if shape.radii.is_zero() {
            ClipShape::Rect(shape.rect)
        } else {
            ClipShape::Rounded(shape)
        },
        scroll: (scrolls(b.overflow_x) || scrolls(b.overflow_y) || scrolled)
            .then_some((content, Point::new(Px(sx), Px(sy)))),
    })
}

fn inset(value: &style::values::computed::position::Inset, basis: f32) -> Option<Px> {
    match value {
        GenericInset::LengthPercentage(lp) => Some(Px(finite(lp.resolve(Length::new(basis)).px()))),
        _ => None,
    }
}

/// The insets of a sticky box, percentages against its containing block.
fn sticky_insets(style: &ComputedValues, basis: Size) -> StickyInsets {
    let p = style.get_position();
    StickyInsets {
        top: inset(&p.top, basis.height.0),
        right: inset(&p.right, basis.width.0),
        bottom: inset(&p.bottom, basis.height.0),
        left: inset(&p.left, basis.width.0),
    }
}

/// True for a `position: fixed` box placed against the viewport: its containing block is the
/// root element, which has none of its own.
fn fixed_to_viewport(ctx: &Ctx<'_>, node: &Node, style: &ComputedValues) -> bool {
    style.clone_position() == Position::Fixed
        && node
            .containing_block()
            .and_then(|cb| ctx.doc.get_node(cb))
            .is_some_and(|cb| {
                cb.containing_block().is_none()
                    || ctx.doc.try_root_element().is_some_and(|r| r.id == cb.id)
                    || !cb.is_element()
            })
}

/// The context of `id`, computing its missing containing blocks first.
pub(super) fn context(ctx: &mut Ctx<'_>, id: NodeId) -> Option<NodeCtx> {
    if let Some(found) = ctx.contexts.get(&id) {
        return Some(*found);
    }
    let mut chain = vec![id];
    let mut current = id;
    while let Some(cb) = ctx.doc.get_node(current).and_then(Node::containing_block) {
        if ctx.contexts.contains_key(&cb) || chain.len() > ctx.max_items {
            break;
        }
        chain.push(cb);
        current = cb;
    }
    for node in chain.into_iter().rev() {
        let computed = compute(ctx, node)?;
        ctx.contexts.insert(node, computed);
    }
    ctx.contexts.get(&id).copied()
}

fn compute(ctx: &mut Ctx<'_>, id: NodeId) -> Option<NodeCtx> {
    let node = ctx.doc.get_node(id)?;
    let location = node.final_layout().location;
    let parent = node
        .containing_block()
        .and_then(|cb| ctx.contexts.get(&cb).copied());
    let top = Place {
        spatial: ctx.doc_scroll,
        clip: None,
    };
    let (base, place) = parent.map_or_else(|| (Point::default(), top), |p| (p.origin, p.children));
    let origin = Point::new(
        Px(finite(base.x.0 + location.x)),
        Px(finite(base.y.0 + location.y)),
    );
    let Some(styles) = node.primary_styles() else {
        return Some(NodeCtx {
            origin,
            group: place,
            own: place,
            children: place,
        });
    };
    let style: &ComputedValues = &styles;
    let place = if fixed_to_viewport(ctx, node, style) {
        Place {
            spatial: SpatialId::ROOT,
            clip: None,
        }
    } else {
        place
    };
    let geom = BoxGeom::of(node, style, origin);
    let mut spatial = place.spatial;
    if style.clone_position() == Position::Sticky {
        let constraint = node
            .containing_block()
            .and_then(|cb| {
                let cb_node = ctx.doc.get_node(cb)?;
                let cb_style = cb_node.primary_styles()?;
                let cb_origin = parent.map_or_else(Point::default, |p| p.origin);
                Some(BoxGeom::of(cb_node, &cb_style, cb_origin).content.rect)
            })
            .map_or(geom.border.rect, |content| {
                scrolled_content(ctx, parent, content)
            });
        spatial = ctx.add_spatial(
            spatial,
            domain_id(id),
            SpatialKind::Sticky {
                frame: geom.border.rect,
                insets: sticky_insets(style, constraint.size),
                constraint,
            },
        );
    }
    let group = Place {
        spatial,
        clip: place.clip,
    };
    let transform =
        effects::document_transform(node, geom.border.rect.origin, ctx.scale).or_else(|| {
            ctx.bound
                .contains(&id)
                .then_some(crate::domain::stacking::Transform::Identity)
        });
    if let Some(transform) = transform {
        spatial = ctx.add_spatial(
            spatial,
            domain_id(id),
            SpatialKind::ReferenceFrame { transform },
        );
    }
    let own = Place {
        spatial,
        clip: place.clip,
    };
    let mut children = own;
    if let Some(Overflowing { shape, scroll }) = overflow(ctx, node, style, &geom) {
        children.clip = Some(ctx.add_clip(own, domain_id(id), shape));
        if let Some((content_size, offset)) = scroll {
            children.spatial = ctx.add_spatial(
                own.spatial,
                domain_id(id),
                SpatialKind::Scroll {
                    scrollport: geom.padding.rect,
                    content_size,
                    offset,
                },
            );
        }
    }
    Some(NodeCtx {
        origin,
        group,
        own,
        children,
    })
}

/// The scrollport and scroll state of the document itself.
pub(super) fn viewport(ctx: &Ctx<'_>, root: &Node) -> (Rect, Size, Point) {
    let viewport = ctx.doc.viewport().window_size;
    let scale = ctx.scale.max(f32::MIN_POSITIVE);
    #[expect(
        clippy::cast_precision_loss,
        reason = "a window side is far below 2^24 device pixels"
    )]
    let (vw, vh) = (viewport.0 as f32 / scale, viewport.1 as f32 / scale);
    let rect = Rect::from_xywh(0.0, 0.0, finite(vw), finite(vh));
    let overflow = root.scrollable_overflow();
    let layout = root.final_layout().size;
    #[expect(clippy::cast_possible_truncation, reason = "layout values fit f32")]
    let content = Size::new(
        Px(finite((overflow.width() / f64::from(scale)) as f32).max(finite(layout.width))),
        Px(finite((overflow.height() / f64::from(scale)) as f32).max(finite(layout.height))),
    );
    let scroll = ctx.doc.viewport_scroll();
    #[expect(clippy::cast_possible_truncation, reason = "layout values fit f32")]
    let offset = Point::new(Px(finite(scroll.x as f32)), Px(finite(scroll.y as f32)));
    (rect, content, offset)
}

/// The nearest element strictly between `child` and `owner` on `child`'s layout ancestors that
/// forms a stacking context, which is where CSS paints `child`, though Blitz lists it with
/// `owner`.
pub(super) fn context_between(ctx: &Ctx<'_>, child: NodeId, owner: NodeId) -> Option<NodeId> {
    let mut current = ctx.doc.get_node(child)?.layout_parent.get();
    let mut steps = 0_usize;
    while let Some(id) = current {
        if id == owner || steps > ctx.max_items {
            return None;
        }
        steps = steps.saturating_add(1);
        let node = ctx.doc.get_node(id)?;
        if let Some(styles) = node.primary_styles()
            && (ctx.bound.contains(&id)
                || effects::forms_context(
                    &styles,
                    super::walk::in_flex_container(ctx, id),
                    effects::document_transform(node, Point::default(), ctx.scale).is_some(),
                ))
        {
            return Some(id);
        }
        current = node.layout_parent.get();
    }
    None
}

/// The constraint of a sticky box whose containing block scrolls: its content box grows to the
/// scrollable overflow, so a header in a scroller sticks for the whole scroll.
fn scrolled_content(ctx: &Ctx<'_>, parent: Option<NodeCtx>, content: Rect) -> Rect {
    let Some(parent) = parent else {
        return content;
    };
    let frame = usize::try_from(parent.children.spatial.0)
        .ok()
        .and_then(|i| ctx.spatial.get(i));
    match frame.map(|f| f.kind) {
        Some(SpatialKind::Scroll {
            scrollport,
            content_size,
            ..
        }) if parent.children.spatial != parent.own.spatial => Rect::new(
            content.origin,
            Size::new(
                Px(content
                    .size
                    .width
                    .0
                    .max(content_size.width.0 - (content.origin.x.0 - scrollport.origin.x.0))),
                Px(content
                    .size
                    .height
                    .0
                    .max(content_size.height.0 - (content.origin.y.0 - scrollport.origin.y.0))),
            ),
        ),
        _ => content,
    }
}
