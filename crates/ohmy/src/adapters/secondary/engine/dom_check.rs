//! The exact check of a parsed tree against the document limits.
//!
//! Blitz builds the tree itself, so this runs after the parse. The HTML pre-scan bounds what
//! the parser can be made to allocate; this walk catches whatever the scan under-counted
//! (implied elements, parser repairs). It walks with an explicit stack, so a deep tree cannot
//! overflow the thread's stack here, and it stops at the first crossing.

use blitz_dom::{BaseDocument, local_name};

use super::limits::{Exceeded, LimitKind, Limits, widen};

/// Depth counts the root element as 1, so `<html><body><div>` puts the `div` at 3. Returns the
/// number of nodes, which the mutation API keeps counting from.
pub(super) fn check_tree(doc: &BaseDocument, limits: &Limits) -> Result<usize, Exceeded> {
    let mut nodes = 0_usize;
    let mut stack = vec![(doc.root_node().id, 0_usize)];
    while let Some((id, depth)) = stack.pop() {
        let Some(node) = doc.get_node(id) else {
            continue;
        };
        nodes = nodes.saturating_add(1);
        limits.check(LimitKind::NodeCount, widen(nodes))?;
        if let Some(attrs) = node.attrs() {
            limits.check(LimitKind::AttributeCount, widen(attrs.len()))?;
            if let Some(style) = node.attr(local_name!("style")) {
                limits.check(LimitKind::InlineStyleBytes, widen(style.len()))?;
            }
        }
        limits.check(LimitKind::DomDepth, widen(depth))?;
        stack.extend(node.children.iter().map(|child| (*child, depth + 1)));
    }
    Ok(nodes)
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
