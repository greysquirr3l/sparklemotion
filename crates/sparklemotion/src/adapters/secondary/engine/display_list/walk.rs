//! The tree walk: visit order, hoisted contexts, and the scope stack.
//!
//! The walk keeps its own stack of tasks instead of recursing, so a deep document costs heap
//! and not thread stack. A visit emits an element's opening items directly and schedules its
//! children and its closing items as tasks, so the closing items come after everything the
//! children emit.
//!
//! Blitz lists an out-of-flow box with its containing block, and a box with a `z-index` with
//! the nearest stacking context it knows. When an element that forms a stacking context sits
//! between the box and that list's owner (an `opacity` wrapper around an absolutely positioned
//! tooltip, a blend mode Blitz does not treat as a context), CSS paints the box inside that
//! element's group. The walk moves it there: a box without a `z-index` after the group's other
//! children, one with a `z-index` among the group's sorted contexts. Its place still comes from
//! its containing block (see [`place`](super::place)).

use blitz_dom::{Node, NodeId};
use style::properties::ComputedValues;
use style::values::specified::box_::DisplayInside;

use crate::domain::fill::{Fill, FillItem};
use crate::domain::geometry::{Rect, RoundedRect};
use crate::domain::item::DisplayItem;
use crate::domain::spatial::{Place, SpatialId, SpatialKind, SpatialNode};

use super::super::limits::LimitKind;
use super::Ctx;
use super::color;
use super::element;
use super::geometry::finite;
use super::paint_order;
use super::place;
use crate::adapters::secondary::engine::query::domain_id;

/// One unit of pending work.
enum Task {
    /// Paint a node.
    Visit { id: NodeId, flex_item: bool },
    /// Emit a closing item.
    Emit(Box<DisplayItem>),
}

/// Walks the document from its root element and fills `ctx.items`.
pub(super) fn run(ctx: &mut Ctx<'_>) {
    let Some(root) = ctx.doc.try_root_element() else {
        return;
    };
    let root_id = root.id;
    let (viewport, content_size, offset) = place::viewport(ctx, root);
    ctx.spatial = vec![SpatialNode::root(domain_id(root_id), viewport)];
    ctx.doc_scroll = ctx.add_spatial(
        SpatialId::ROOT,
        domain_id(root_id),
        SpatialKind::Scroll {
            scrollport: viewport,
            content_size,
            offset,
        },
    );
    paint_canvas(ctx, root, viewport);
    // Every node is visited once, so the number of visits is bounded by the tree. The count is a
    // second guard in case a damaged tree lists a node twice.
    let mut visits = 0_usize;
    drain(ctx, root_id, &mut visits);
    // The top layer, oldest first, above everything else and outside its ancestors' groups.
    // Each element's place still comes from its containing block, the viewport.
    for top in ctx.top_layer.clone() {
        ctx.walking_top = Some(top);
        drain(ctx, top, &mut visits);
    }
    ctx.walking_top = None;
}

/// Walks the subtree of `start` to the end.
fn drain(ctx: &mut Ctx<'_>, start: NodeId, visits: &mut usize) {
    let mut stack = vec![Task::Visit {
        id: start,
        flex_item: false,
    }];
    while let Some(task) = stack.pop() {
        if ctx.refused() {
            return;
        }
        match task {
            Task::Emit(item) => ctx.emit(*item),
            Task::Visit { id, flex_item } => {
                *visits = visits.saturating_add(1);
                if *visits > ctx.max_items {
                    ctx.refuse(LimitKind::DisplayItems, *visits, ctx.max_items);
                    return;
                }
                visit(ctx, &mut stack, id, flex_item);
            }
        }
    }
}

/// The canvas takes the root's background colour, or the body's when the root has none, and
/// that element does not paint it again (CSS Backgrounds 3, section 2.11.2). It sits on the
/// viewport, so it covers it however far the document scrolls.
fn paint_canvas(ctx: &mut Ctx<'_>, root: &Node, viewport: Rect) {
    let background = |node: &Node| {
        node.primary_styles().and_then(|s| {
            let c = color::resolve(&s.get_background().background_color, &s.clone_color());
            (c.a > 0.0).then_some(c)
        })
    };
    let source = background(root).map(|c| (root, c)).or_else(|| {
        root.children
            .iter()
            .filter_map(|id| ctx.doc.get_node(*id))
            .find(|n| {
                n.is_element()
                    && n.data
                        .is_element_with_tag_name(&blitz_dom::local_name!("body"))
            })
            .and_then(|body| background(body).map(|c| (body, c)))
    });
    let Some((node, fill)) = source else { return };
    let layout = root.final_layout();
    let rect = Rect::from_xywh(
        0.0,
        0.0,
        finite(layout.size.width.max(viewport.size.width.0)),
        finite(layout.size.height.max(viewport.size.height.0)),
    );
    ctx.canvas_source = Some(node.id);
    ctx.place = Place::default();
    ctx.emit(DisplayItem::Fill(FillItem {
        node: domain_id(root.id),
        shape: RoundedRect::square(rect),
        fill: Fill::Solid(fill),
    }));
}

use paint_order::Listed;

fn visit(ctx: &mut Ctx<'_>, stack: &mut Vec<Task>, id: NodeId, flex_item: bool) {
    // A top-layer element paints in its own pass, after everything else.
    if ctx.top_layer.contains(&id) && ctx.walking_top != Some(id) {
        return;
    }
    let Some(node) = ctx.doc.get_node(id) else {
        return;
    };
    if node.element_data().is_none() {
        return;
    }
    let Some(styles) = node.primary_styles() else {
        return;
    };
    let style: &ComputedValues = &styles;
    let Some(here) = place::context(ctx, id) else {
        return;
    };
    let Some(closing) = element::open(ctx, node, style, &here, flex_item) else {
        return;
    };

    let moved_here = ctx.relocated.remove(&id).unwrap_or_default();
    let (mut negative, mut positive) = (Vec::new(), Vec::new());
    if let Some(sc) = node.stacking_context.as_deref() {
        negative.extend(sc.neg_z_hoisted_children().map(|c| (c.node_id, c.z_index)));
        positive.extend(sc.pos_z_hoisted_children().map(|c| (c.node_id, c.z_index)));
    }
    let painted: Vec<Listed> = node
        .paint_children
        .borrow()
        .as_ref()
        .map_or_else(Vec::new, |c| c.iter().map(|&child| (child, 0)).collect());
    let mut negative = keep_here(ctx, id, std::mem::take(&mut negative));
    let mut painted = keep_here(ctx, id, painted);
    let mut positive = keep_here(ctx, id, std::mem::take(&mut positive));
    for (child, z) in moved_here {
        match z {
            ..0 => negative.push((child, z)),
            0 => painted.push((child, z)),
            _ => positive.push((child, z)),
        }
    }
    // Positioned boxes and context roots without a `z-index` paint after the in-flow content,
    // in tree order, however Blitz listed them.
    let painted = paint_order::painted(ctx, id, painted);
    negative.sort_by_key(|&(_, z)| z);
    positive.sort_by_key(|&(_, z)| z);

    // Stack order is the reverse of paint order: closing items first, then the positive
    // contexts, the paint children, and the negative contexts last.
    for item in closing {
        stack.push(Task::Emit(Box::new(item)));
    }
    let child_flex = matches!(
        style.clone_display().inside(),
        DisplayInside::Flex | DisplayInside::Grid
    );
    let task = |ctx: &Ctx<'_>, (child, _): Listed, in_flow: bool| Task::Visit {
        id: child,
        flex_item: if in_flow {
            child_flex
        } else {
            in_flex_container(ctx, child)
        },
    };
    for entry in positive.into_iter().rev() {
        stack.push(task(ctx, entry, false));
    }
    for entry in painted.into_iter().rev() {
        let in_flow = ctx
            .doc
            .get_node(entry.0)
            .is_some_and(|n| n.layout_parent.get() == Some(id));
        stack.push(task(ctx, entry, in_flow));
    }
    for entry in negative.into_iter().rev() {
        stack.push(task(ctx, entry, false));
    }
}

/// The entries of `owner`'s lists that CSS paints with `owner`; the others are handed to the
/// stacking context they belong in, which the walk reaches later because it is a descendant.
fn keep_here(ctx: &mut Ctx<'_>, owner: NodeId, listed: Vec<Listed>) -> Vec<Listed> {
    let mut kept = Vec::with_capacity(listed.len());
    for (child, z) in listed {
        if ctx.doc.get_node(child).is_none() {
            continue;
        }
        match place::context_between(ctx, child, owner) {
            Some(group) => ctx.relocated.entry(group).or_default().push((child, z)),
            None => kept.push((child, z)),
        }
    }
    kept
}

/// True when the parent of `id` lays its children out as a flex or grid container. A static item
/// of one with a non-zero `z-index` forms a stacking context, and a hoisted item is visited far
/// from its parent in the walk, so the parent is looked up here.
pub(super) fn in_flex_container(ctx: &Ctx<'_>, id: NodeId) -> bool {
    ctx.doc
        .get_node(id)
        .and_then(|n| n.parent)
        .and_then(|p| ctx.doc.get_node(p))
        .and_then(|p| p.primary_styles())
        .is_some_and(|s| {
            matches!(
                s.clone_display().inside(),
                DisplayInside::Flex | DisplayInside::Grid
            )
        })
}
