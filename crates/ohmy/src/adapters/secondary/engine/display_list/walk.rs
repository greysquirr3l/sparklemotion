//! The tree walk: visit order, hoisted contexts, and the scope stack.
//!
//! The walk keeps its own stack of tasks instead of recursing, so a deep document costs heap
//! and not thread stack. A visit emits an element's opening items directly and schedules its
//! children and its closing items as tasks, so the closing items come after everything the
//! children emit.

use blitz_dom::{Node, NodeId};
use style::properties::ComputedValues;
use style::values::specified::box_::DisplayInside;

use crate::domain::fill::{Fill, FillItem};
use crate::domain::geometry::{Point, Px, Rect, RoundedRect};
use crate::domain::item::DisplayItem;

use super::super::limits::LimitKind;
use super::Ctx;
use super::color;
use super::element::{self, Opened};
use super::geometry::finite;
use crate::adapters::secondary::engine::query::domain_id;

/// One unit of pending work.
enum Task {
    /// Paint a node whose position is `base` plus its own layout location.
    Visit {
        id: NodeId,
        base: Point,
        flex_item: bool,
    },
    /// Emit a closing item.
    Emit(Box<DisplayItem>),
}

/// Walks the document from its root element and fills `ctx.items`.
pub(super) fn run(ctx: &mut Ctx<'_>) {
    let Some(root) = ctx.doc.try_root_element() else {
        return;
    };
    let root_id = root.id;
    paint_canvas(ctx, root);
    let mut stack = vec![Task::Visit {
        id: root_id,
        base: Point::default(),
        flex_item: false,
    }];
    // Every node is visited once, so the number of visits is bounded by the tree. The count is a
    // second guard in case a damaged tree lists a node twice.
    let mut visits = 0_usize;
    while let Some(task) = stack.pop() {
        if ctx.refused() {
            return;
        }
        match task {
            Task::Emit(item) => ctx.emit(*item),
            Task::Visit {
                id,
                base,
                flex_item,
            } => {
                visits = visits.saturating_add(1);
                if visits > ctx.max_items {
                    ctx.refuse(LimitKind::DisplayItems, visits, ctx.max_items);
                    return;
                }
                visit(ctx, &mut stack, id, base, flex_item);
            }
        }
    }
}

/// The canvas takes the root's background colour, or the body's when the root has none, and
/// that element does not paint it again (CSS Backgrounds 3, section 2.11.2).
fn paint_canvas(ctx: &mut Ctx<'_>, root: &Node) {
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
    let viewport = ctx.doc.viewport().window_size;
    let scale = ctx.scale.max(f32::MIN_POSITIVE);
    #[expect(
        clippy::cast_precision_loss,
        reason = "a window side is far below 2^24 device pixels"
    )]
    let (vw, vh) = (viewport.0 as f32 / scale, viewport.1 as f32 / scale);
    let rect = Rect::from_xywh(
        0.0,
        0.0,
        finite(layout.size.width.max(vw)),
        finite(layout.size.height.max(vh)),
    );
    ctx.canvas_source = Some(node.id);
    ctx.emit(DisplayItem::Fill(FillItem {
        node: domain_id(root.id),
        shape: RoundedRect::square(rect),
        fill: Fill::Solid(fill),
    }));
}

fn visit(ctx: &mut Ctx<'_>, stack: &mut Vec<Task>, id: NodeId, base: Point, flex_item: bool) {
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
    let location = node.final_layout().location;
    let origin = Point::new(
        Px(finite(base.x.0 + location.x)),
        Px(finite(base.y.0 + location.y)),
    );
    let Some(Opened {
        closing,
        content_base,
    }) = element::open(ctx, node, style, origin, flex_item)
    else {
        return;
    };

    // Stack order is the reverse of paint order: closing items first, then the positive
    // contexts, the paint children, and the negative contexts last.
    for item in closing {
        stack.push(Task::Emit(Box::new(item)));
    }
    let child_flex = matches!(
        style.clone_display().inside(),
        DisplayInside::Flex | DisplayInside::Grid
    );
    let hoisted = |ctx: &Ctx<'_>, range: HoistedRange| -> Vec<Task> {
        let Some(sc) = node.stacking_context.as_deref() else {
            return Vec::new();
        };
        let list = match range {
            HoistedRange::Negative => sc.neg_z_hoisted_children().collect::<Vec<_>>(),
            HoistedRange::Positive => sc.pos_z_hoisted_children().collect::<Vec<_>>(),
        };
        list.into_iter()
            .filter(|child| ctx.doc.get_node(child.node_id).is_some())
            .map(|child| {
                let at = child.position(node.tree(), node.id);
                Task::Visit {
                    id: child.node_id,
                    base: Point::new(
                        Px(finite(content_base.x.0 + at.x)),
                        Px(finite(content_base.y.0 + at.y)),
                    ),
                    flex_item: in_flex_container(ctx, child.node_id),
                }
            })
            .collect()
    };
    let mut positive = hoisted(ctx, HoistedRange::Positive);
    positive.reverse();
    stack.extend(positive);
    let in_flow: Vec<NodeId> = node
        .paint_children
        .borrow()
        .as_ref()
        .map_or_else(Vec::new, |c| c.iter().copied().collect());
    for child in in_flow.into_iter().rev() {
        stack.push(Task::Visit {
            id: child,
            base: content_base,
            flex_item: child_flex,
        });
    }
    let mut negative = hoisted(ctx, HoistedRange::Negative);
    negative.reverse();
    stack.extend(negative);
}

/// True when the parent of `id` lays its children out as a flex or grid container. A static item
/// of one with a non-zero `z-index` forms a stacking context, and a hoisted item is visited far
/// from its parent in the walk, so the parent is looked up here.
fn in_flex_container(ctx: &Ctx<'_>, id: NodeId) -> bool {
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

#[derive(Clone, Copy)]
enum HoistedRange {
    Negative,
    Positive,
}
