//! Keyed lists: runs matched by key, so a reordered list moves its nodes instead of rewriting
//! them, and removing the first item removes only that item.
//!
//! The runs that keep their relative order (the longest increasing run of old positions) stay
//! where they are; every other kept run is moved before the run that follows it. Working from
//! the end, the run that follows is always in its final place.

use std::collections::{HashMap, HashSet};

use crate::domain::ids::NodeId;
use crate::domain::template::{Fragment, TemplateNode, Text};

use super::{DomOp, Mounted, TemplateDom, Writer};

/// True when every new node is a keyed run with a key of its own and every old node is a keyed
/// run: the list can be matched by key.
pub(super) fn is_keyed<H, V>(old: &[Mounted], new: &[TemplateNode<H, V>]) -> bool {
    let mut seen = HashSet::with_capacity(new.len());
    let new_keyed = !new.is_empty()
        && new.iter().all(|node| match node {
            TemplateNode::Fragment(Fragment {
                key: Some(key),
                tag: _,
                children: _,
            }) => seen.insert(key),
            _ => false,
        });
    new_keyed
        && old.iter().all(|node| {
            matches!(
                node,
                Mounted::Fragment {
                    key: Some(_),
                    tag: _,
                    children: _
                }
            )
        })
}

const fn key_of<H, V>(node: &TemplateNode<H, V>) -> Option<&Text> {
    match node {
        TemplateNode::Fragment(Fragment {
            key,
            tag: _,
            children: _,
        }) => key.as_ref(),
        _ => None,
    }
}

/// The positions in `sources` (old positions, `None` for new runs) that form the longest
/// strictly increasing run of old positions.
fn longest_increasing(sources: &[Option<usize>]) -> HashSet<usize> {
    // `tails[k]` is the position in `sources` that ends the best run of length k + 1.
    let mut tails: Vec<usize> = Vec::new();
    let mut previous: Vec<Option<usize>> = vec![None; sources.len()];
    for (at, source) in sources.iter().enumerate() {
        let Some(value) = *source else {
            continue;
        };
        let value_at = |p: &usize| sources.get(*p).copied().flatten().unwrap_or(0);
        let place = tails.partition_point(|p| value_at(p) < value);
        if let Some(slot) = previous.get_mut(at) {
            *slot = place.checked_sub(1).and_then(|k| tails.get(k).copied());
        }
        if place == tails.len() {
            tails.push(at);
        } else if let Some(tail) = tails.get_mut(place) {
            *tail = at;
        }
    }
    let mut keep = HashSet::with_capacity(tails.len());
    let mut at = tails.last().copied();
    while let Some(position) = at {
        keep.insert(position);
        at = previous.get(position).copied().flatten();
    }
    keep
}

/// The document nodes directly under the parent that `mounted` stands for, in order.
fn top_nodes(mounted: &Mounted, out: &mut Vec<NodeId>) {
    match mounted {
        Mounted::Element {
            id,
            tag: _,
            attributes: _,
            children: _,
        }
        | Mounted::Text {
            id: Some(id),
            text: _,
        } => out.push(*id),
        Mounted::Text { id: None, text: _ } => {}
        Mounted::Fragment {
            children,
            tag: _,
            key: _,
        } => {
            for child in children {
                top_nodes(child, out);
            }
        }
    }
}

impl<D: TemplateDom, H, V> Writer<'_, D, H, V> {
    pub(super) fn patch_keyed(
        &mut self,
        parent: NodeId,
        old: Vec<Mounted>,
        new: Vec<TemplateNode<H, V>>,
        mut next: Option<NodeId>,
    ) -> Result<Vec<Mounted>, D::Error> {
        let wanted: HashSet<Text> = new.iter().filter_map(key_of).cloned().collect();
        let mut by_key: HashMap<Text, (usize, Mounted)> = HashMap::with_capacity(old.len());
        for (position, mounted) in old.into_iter().enumerate() {
            let key = match &mounted {
                Mounted::Fragment {
                    key: Some(key),
                    tag: _,
                    children: _,
                } if wanted.contains(key) => key.clone(),
                _ => {
                    self.remove(&mounted)?;
                    continue;
                }
            };
            by_key.insert(key, (position, mounted));
        }
        let sources: Vec<Option<usize>> = new
            .iter()
            .map(|node| key_of(node).and_then(|k| by_key.get(k)).map(|(p, _)| *p))
            .collect();
        let keep = longest_increasing(&sources);

        let mut out = Vec::with_capacity(new.len());
        for (index, node) in new.into_iter().enumerate().rev() {
            let previous = key_of(&node).and_then(|k| by_key.remove(k));
            let mounted = match previous {
                Some((_, previous)) => {
                    let mut was = Vec::new();
                    top_nodes(&previous, &mut was);
                    let mounted = self.patch_node(parent, previous, node, next)?;
                    let mut now = Vec::new();
                    top_nodes(&mounted, &mut now);
                    // A run that stays put but gained a top-level node had it inserted before
                    // `next`, which may not be right after the run yet: moving the whole run
                    // there puts them together.
                    if !keep.contains(&index) || was != now {
                        self.move_before(&mounted, next)?;
                    }
                    mounted
                }
                None => self.mount_node(parent, node, next)?,
            };
            if let Some(first) = mounted.first_node() {
                next = Some(first);
            }
            out.push(mounted);
        }
        out.reverse();
        Ok(out)
    }

    fn move_before(&mut self, mounted: &Mounted, before: Option<NodeId>) -> Result<(), D::Error> {
        let mut nodes = Vec::new();
        top_nodes(mounted, &mut nodes);
        for node in nodes {
            self.dom.apply(DomOp::Move { node, before })?;
            self.stats.moved += 1;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::longest_increasing;

    #[test]
    fn the_longest_increasing_run_skips_new_items() {
        let keep = longest_increasing(&[Some(2), None, Some(0), Some(1), Some(3)]);
        let mut keep: Vec<_> = keep.into_iter().collect();
        keep.sort_unstable();
        assert_eq!(keep, [2, 3, 4]);
        assert!(longest_increasing(&[None, None]).is_empty());
    }
}
