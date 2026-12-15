//! Keyboard focus order: which element Tab and Shift-Tab move to.
//!
//! HTML's sequential focus order: elements with a positive `tabindex` first, by value and then
//! document order, then the elements with `tabindex` 0 or a natural tab stop, in document order.
//! A negative `tabindex` can be focused by a click or from code but is skipped by Tab.

use super::ids::NodeId;

/// A focusable element, listed in document order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Focusable {
    /// The element.
    pub node: NodeId,
    /// Its `tabindex`, 0 when it has none.
    pub tab_index: i32,
}

/// The Tab order of `focusable`, which is in document order.
///
/// ```
/// use sparklemotion::domain::focus::{Focusable, tab_order};
/// use sparklemotion::domain::ids::NodeId;
///
/// let at = |n, tab_index| Focusable { node: NodeId(n), tab_index };
/// let order = tab_order(&[at(1, 0), at(2, 2), at(3, -1), at(4, 1), at(5, 0)]);
/// assert_eq!(order, [NodeId(4), NodeId(2), NodeId(1), NodeId(5)]);
/// ```
#[must_use]
pub fn tab_order(focusable: &[Focusable]) -> Vec<NodeId> {
    let mut positive: Vec<Focusable> = focusable
        .iter()
        .copied()
        .filter(|f| f.tab_index > 0)
        .collect();
    positive.sort_by_key(|f| f.tab_index);
    positive
        .into_iter()
        .chain(focusable.iter().copied().filter(|f| f.tab_index == 0))
        .map(|f| f.node)
        .collect()
}

/// The element Tab (or Shift-Tab when `backwards`) moves to from `current`.
///
/// `None` when focus leaves the document past its first or last stop. From nothing, or from an element outside
/// the order, Tab starts at the first stop and Shift-Tab at the last.
///
/// ```
/// use sparklemotion::domain::focus::next_stop;
/// use sparklemotion::domain::ids::NodeId;
///
/// let order = [NodeId(1), NodeId(2)];
/// assert_eq!(next_stop(&order, Some(NodeId(1)), false), Some(NodeId(2)));
/// assert_eq!(next_stop(&order, Some(NodeId(2)), false), None);
/// assert_eq!(next_stop(&order, None, true), Some(NodeId(2)));
/// ```
#[must_use]
pub fn next_stop(order: &[NodeId], current: Option<NodeId>, backwards: bool) -> Option<NodeId> {
    let at = current.and_then(|c| order.iter().position(|n| *n == c));
    match (at, backwards) {
        (None, false) => order.first().copied(),
        (None, true) => order.last().copied(),
        (Some(i), false) => order.get(i.checked_add(1)?).copied(),
        (Some(i), true) => order.get(i.checked_sub(1)?).copied(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        // Every stop is visited once going forwards, and backwards visits the same in reverse.
        #[test]
        fn tabbing_visits_every_stop_once(indices in proptest::collection::vec(-2_i32..4, 0..20)) {
            let focusable: Vec<Focusable> = indices
                .iter()
                .enumerate()
                .map(|(i, t)| Focusable { node: NodeId(i as u64), tab_index: *t })
                .collect();
            let order = tab_order(&focusable);
            let mut forward = Vec::new();
            let mut at = None;
            while let Some(next) = next_stop(&order, at, false) {
                forward.push(next);
                at = Some(next);
            }
            let mut backward = Vec::new();
            let mut at = None;
            while let Some(next) = next_stop(&order, at, true) {
                backward.push(next);
                at = Some(next);
            }
            backward.reverse();
            prop_assert_eq!(&forward, &order);
            prop_assert_eq!(&backward, &order);
            prop_assert_eq!(order.len(), indices.iter().filter(|t| **t >= 0).count());
        }
    }
}
