//! Step 8 of CSS 2 Appendix E: the positioned boxes of a stacking context, painted in tree order
//! after its in-flow content.
//!
//! Blitz lists a relatively positioned box with its parent, and an absolutely positioned one
//! with its containing block. When the parent is an ordinary block (`body`, say) the two lists
//! differ: the relative box paints with `body`, and the absolute one, listed after `body` with
//! the root, paints over it even when it comes first in the document. So a blob placed behind a
//! glass panel showed in front of it.
//!
//! CSS paints every box of step 8 of a stacking context in one pass, in tree order: positioned
//! boxes with `z-index: auto` or `0`, and boxes that form a stacking context without a
//! `z-index` (opacity, transforms, filters). A box that is not one of them and does not form a
//! context paints its in-flow content in place but none of its step-8 descendants: those belong
//! to the nearest ancestor that is positioned or forms a context. So when the walk reaches such
//! an ancestor, it pulls them up through the ordinary boxes in between, and paints them after
//! its other children, in document order.

use std::collections::HashMap;

use blitz_dom::NodeId;
use style::computed_values::position::T as Position;

use super::Ctx;
use super::effects;
use super::place;
use crate::domain::geometry::Point;

/// A child to paint and its `z-index` order (0 for `auto`).
pub(super) type Listed = (NodeId, i32);

/// `owner`'s painted children (`z-index` 0 and `auto`) in the order CSS paints them.
///
/// For an ordinary box this drops the step-8 boxes an ancestor already took. For an element
/// that is positioned, forms a context, or is the root, the in-flow children keep Blitz's order
/// and the step-8 boxes, its own and those pulled up from ordinary descendants, follow in
/// document order.
pub(super) fn painted(ctx: &mut Ctx<'_>, owner: NodeId, listed: Vec<Listed>) -> Vec<Listed> {
    if !paints_step_eight(ctx, owner) {
        return listed
            .into_iter()
            .filter(|(child, _)| !ctx.pulled.contains(child))
            .collect();
    }
    let (mut eight, flow): (Vec<Listed>, Vec<Listed>) = listed
        .into_iter()
        .partition(|(child, _)| joins_step_eight(ctx, *child));
    // Through the ordinary boxes in flow, down to the step-8 boxes under them.
    let mut ordinary: Vec<NodeId> = flow.iter().map(|(child, _)| *child).collect();
    let mut steps = 0_usize;
    while let Some(parent) = ordinary.pop() {
        steps = steps.saturating_add(1);
        if steps > ctx.max_items {
            break;
        }
        for child in children(ctx, parent) {
            if place::context_between(ctx, child, parent).is_some() {
                continue;
            }
            if joins_step_eight(ctx, child) {
                ctx.pulled.insert(child);
                eight.push((child, 0));
            } else {
                ordinary.push(child);
            }
        }
    }
    if eight.len() > 1 {
        let order = tree_order(ctx);
        eight.sort_by_key(|(child, _)| order.get(child).copied().unwrap_or(usize::MAX));
    }
    let mut out = flow;
    out.extend(eight);
    out
}

/// Blitz's paint list of `id`.
fn children(ctx: &Ctx<'_>, id: NodeId) -> Vec<NodeId> {
    ctx.doc
        .get_node(id)
        .and_then(|n| n.paint_children.borrow().as_ref().map(|c| c.to_vec()))
        .unwrap_or_default()
}

/// True when `id` paints the step-8 boxes under it: the root, a positioned box, or a box that
/// forms a stacking context.
fn paints_step_eight(ctx: &Ctx<'_>, id: NodeId) -> bool {
    ctx.doc.try_root_element().is_some_and(|r| r.id == id) || joins_step_eight(ctx, id)
}

/// True when `id` paints in step 8 of its stacking context: it is positioned, or it forms a
/// stacking context. (A `z-index` other than 0 lists it among the sorted contexts instead.)
fn joins_step_eight(ctx: &Ctx<'_>, id: NodeId) -> bool {
    let Some(node) = ctx.doc.get_node(id) else {
        return false;
    };
    if node.element_data().is_none() {
        return false;
    }
    let Some(style) = node.primary_styles() else {
        return false;
    };
    style.clone_position() != Position::Static
        || ctx.bound.contains(&id)
        || effects::forms_context(
            &style,
            super::walk::in_flex_container(ctx, id),
            effects::document_transform(node, Point::default()).is_some(),
        )
}

/// Every node's index in a pre-order walk of the layout tree (pseudo-elements and anonymous
/// boxes included), worked out once per build.
fn tree_order<'c>(ctx: &'c mut Ctx<'_>) -> &'c HashMap<NodeId, usize> {
    if ctx.tree_order.is_none() {
        let mut order = HashMap::new();
        let mut stack: Vec<NodeId> = ctx
            .doc
            .try_root_element()
            .map(|r| r.id)
            .into_iter()
            .collect();
        while let Some(id) = stack.pop() {
            if order.len() > ctx.max_items {
                break;
            }
            let index = order.len();
            order.insert(id, index);
            if let Some(node) = ctx.doc.get_node(id)
                && let Some(children) = node.layout_children.borrow().as_ref()
            {
                stack.extend(children.iter().rev());
            }
        }
        ctx.tree_order = Some(order);
    }
    ctx.tree_order.get_or_insert_default()
}
