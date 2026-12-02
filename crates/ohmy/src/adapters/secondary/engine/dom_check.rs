//! The exact check of a parsed tree against the document limits.
//!
//! Blitz builds the tree itself, so this runs after the parse. The HTML pre-scan bounds what
//! the parser can be made to allocate; this walk catches whatever the scan under-counted
//! (implied elements, parser repairs). It walks with an explicit stack, so a deep tree cannot
//! overflow the thread's stack here, and it stops at the first crossing.

use blitz_dom::{BaseDocument, local_name};

use super::limits::{Exceeded, LimitKind, Limits, widen};

/// What the exact walk measured, for the mutation API to keep counting from.
#[derive(Debug, Clone, Copy)]
pub(super) struct TreeSize {
    /// Nodes in the tree.
    pub(super) nodes: usize,
    /// Element nodes in the tree, which the cascade-cost estimate charges selectors against.
    pub(super) elements: usize,
    /// The most element children any one parent has, which the cascade-cost estimate squares.
    pub(super) max_siblings: usize,
}

/// Depth counts the root element as 1, so `<html><body><div>` puts the `div` at 3.
pub(super) fn check_tree(doc: &BaseDocument, limits: &Limits) -> Result<TreeSize, Exceeded> {
    let mut nodes = 0_usize;
    let mut max_siblings = 0_usize;
    let mut element_count = 0_usize;
    let mut stack = vec![(doc.root_node().id, 0_usize)];
    while let Some((id, depth)) = stack.pop() {
        let Some(node) = doc.get_node(id) else {
            continue;
        };
        nodes = nodes.saturating_add(1);
        if node.is_element() {
            element_count = element_count.saturating_add(1);
        }
        limits.check(LimitKind::NodeCount, widen(nodes))?;
        if let Some(attrs) = node.attrs() {
            limits.check(LimitKind::AttributeCount, widen(attrs.len()))?;
            if let Some(style) = node.attr(local_name!("style")) {
                limits.check(LimitKind::InlineStyleBytes, widen(style.len()))?;
            }
        }
        limits.check(LimitKind::DomDepth, widen(depth))?;
        let elements = node
            .children
            .iter()
            .filter(|child| {
                doc.get_node(**child)
                    .is_some_and(blitz_dom::Node::is_element)
            })
            .count();
        max_siblings = max_siblings.max(elements);
        stack.extend(node.children.iter().map(|child| (*child, depth + 1)));
    }
    Ok(TreeSize {
        nodes,
        elements: element_count,
        max_siblings,
    })
}

/// What a tree measures, for tests that need the exact boundary of a limit.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TreeStats {
    pub(super) nodes: usize,
    pub(super) depth: usize,
    pub(super) attributes: usize,
}

#[cfg(test)]
pub(super) fn tree_stats(doc: &BaseDocument) -> TreeStats {
    let mut stats = TreeStats {
        nodes: 0,
        depth: 0,
        attributes: 0,
    };
    let mut stack = vec![(doc.root_node().id, 0_usize)];
    while let Some((id, depth)) = stack.pop() {
        let Some(node) = doc.get_node(id) else {
            continue;
        };
        stats.nodes += 1;
        stats.depth = stats.depth.max(depth);
        stats.attributes = stats.attributes.max(node.attrs().map_or(0, <[_]>::len));
        stack.extend(node.children.iter().map(|child| (*child, depth + 1)));
    }
    stats
}
