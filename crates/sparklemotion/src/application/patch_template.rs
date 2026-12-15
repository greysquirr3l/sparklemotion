//! Put a template into a document, then patch the document when the template is evaluated
//! again.
//!
//! [`MountedTemplate`] remembers which document node each template node became. Patching with a
//! new evaluation of the same template compares the two trees and writes only the differences:
//! a changed attribute is set, a changed text is replaced, and a fragment whose branch changed is
//! removed and inserted again. A list whose runs all carry a key (`key={..}` in a `for`) is
//! matched by key, and its nodes are moved when it is reordered. Other nodes match by
//! position, so a list without keys that shrinks loses its last
//! items and one that grows gains new ones at the end.

use crate::domain::ids::NodeId;
use crate::domain::template::{Fragment, Listen, TemplateElement, TemplateNode, Text};

/// One write to a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DomOp<'a> {
    /// Insert an element with its attributes under `parent`, before `before` or at the end.
    /// Returns the new element.
    InsertElement {
        /// The parent element.
        parent: NodeId,
        /// The sibling to insert before; `None` appends.
        before: Option<NodeId>,
        /// The tag name.
        tag: &'a str,
        /// The attributes.
        attributes: &'a [(&'a str, &'a str)],
    },
    /// Insert a text node under `parent`, before `before` or at the end. Returns the new node.
    InsertText {
        /// The parent element.
        parent: NodeId,
        /// The sibling to insert before; `None` appends.
        before: Option<NodeId>,
        /// The text.
        text: &'a str,
    },
    /// Replace the text of a text node.
    SetText {
        /// The text node.
        node: NodeId,
        /// The new text.
        text: &'a str,
    },
    /// Set an attribute.
    SetAttribute {
        /// The element.
        node: NodeId,
        /// The attribute name.
        name: &'a str,
        /// The value.
        value: &'a str,
    },
    /// Remove an attribute.
    RemoveAttribute {
        /// The element.
        node: NodeId,
        /// The attribute name.
        name: &'a str,
    },
    /// Remove a node and everything under it.
    Remove {
        /// The node.
        node: NodeId,
    },
    /// Move a node, with everything under it, among its siblings: before `before`, or to the
    /// end of its parent. The node stays in the document, so it keeps its state and focus.
    Move {
        /// The node.
        node: NodeId,
        /// The sibling to move before; `None` moves to the end.
        before: Option<NodeId>,
    },
}

/// The document a template is written into.
pub trait TemplateDom {
    /// The adapter's typed failure.
    type Error;

    /// Applies one write. Inserts return the new node; the other writes return `None`.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for a node that is gone, a bad name, or a write over a
    /// document limit.
    fn apply(&mut self, op: DomOp<'_>) -> Result<Option<NodeId>, Self::Error>;
}

/// The writes a mount or patch made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PatchStats {
    /// Elements and text nodes inserted.
    pub inserted: usize,
    /// Nodes removed (each removal takes its subtree with it).
    pub removed: usize,
    /// Attributes set or removed.
    pub attributes: usize,
    /// Text nodes whose text was replaced.
    pub texts: usize,
    /// Nodes moved to a new place among their siblings (a keyed list reordered).
    pub moved: usize,
}

impl PatchStats {
    /// True when nothing was written.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.inserted == 0
            && self.removed == 0
            && self.attributes == 0
            && self.texts == 0
            && self.moved == 0
    }
}

/// A handler attached to a document node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listener<H> {
    /// The element.
    pub node: NodeId,
    /// The event.
    pub event: Listen,
    /// The handler.
    pub handler: H,
}

/// What a mount or patch did: its writes and the handlers now attached, for every element of
/// the template (the old handlers are all replaced).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patched<H, V = ()> {
    /// The writes.
    pub stats: PatchStats,
    /// Every handler of the template, on its element.
    pub listeners: Vec<Listener<H>>,
    /// Every native view of the template, with the `name` of the slot element it is for.
    pub slots: Vec<(Text, V)>,
}

/// A template written into a document, with the node each part became.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountedTemplate {
    parent: NodeId,
    nodes: Vec<Mounted>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Mounted {
    Element {
        id: NodeId,
        tag: Text,
        attributes: Vec<(Text, Text)>,
        children: Vec<Self>,
    },
    /// Empty text has no node.
    Text { id: Option<NodeId>, text: Text },
    Fragment {
        tag: u32,
        key: Option<Text>,
        children: Vec<Self>,
    },
}

impl Mounted {
    /// The first document node of this part, if it has one.
    fn first_node(&self) -> Option<NodeId> {
        match self {
            Self::Element {
                id,
                tag: _,
                attributes: _,
                children: _,
            } => Some(*id),
            Self::Text { id, text: _ } => *id,
            Self::Fragment {
                children,
                tag: _,
                key: _,
            } => children.iter().find_map(Self::first_node),
        }
    }

    /// How many document nodes this part holds, counting subtrees as one.
    fn node_count(&self) -> usize {
        match self {
            Self::Element {
                id: _,
                tag: _,
                attributes: _,
                children: _,
            } => 1,
            Self::Text { id, text: _ } => usize::from(id.is_some()),
            Self::Fragment {
                children,
                tag: _,
                key: _,
            } => children.iter().map(Self::node_count).sum(),
        }
    }
}

struct Writer<'d, D, H, V> {
    dom: &'d mut D,
    stats: PatchStats,
    listeners: Vec<Listener<H>>,
    slots: Vec<(Text, V)>,
}

impl MountedTemplate {
    /// Writes `nodes` into `parent` after its existing children.
    ///
    /// # Errors
    ///
    /// Returns the first error of the document; what was written before it stays.
    pub fn mount<D: TemplateDom, H, V>(
        dom: &mut D,
        parent: NodeId,
        nodes: Vec<TemplateNode<H, V>>,
    ) -> Result<(Self, Patched<H, V>), D::Error> {
        let mut writer = Writer {
            dom,
            stats: PatchStats::default(),
            listeners: Vec::new(),
            slots: Vec::new(),
        };
        let nodes = writer.patch_list(parent, Vec::new(), nodes, None)?;
        let patched = Patched {
            stats: writer.stats,
            listeners: writer.listeners,
            slots: writer.slots,
        };
        Ok((Self { parent, nodes }, patched))
    }

    /// Writes the differences between the template as mounted and `nodes`, a new evaluation of
    /// it.
    ///
    /// # Errors
    ///
    /// Returns the first error of the document. The record of what is mounted is then out of
    /// step with the document, so the caller should remove the parent's children and mount
    /// again.
    pub fn patch<D: TemplateDom, H, V>(
        &mut self,
        dom: &mut D,
        nodes: Vec<TemplateNode<H, V>>,
    ) -> Result<Patched<H, V>, D::Error> {
        let mut writer = Writer {
            dom,
            stats: PatchStats::default(),
            listeners: Vec::new(),
            slots: Vec::new(),
        };
        let old = std::mem::take(&mut self.nodes);
        self.nodes = writer.patch_list(self.parent, old, nodes, None)?;
        Ok(Patched {
            stats: writer.stats,
            listeners: writer.listeners,
            slots: writer.slots,
        })
    }

    /// The element the template is written into.
    #[must_use]
    pub const fn parent(&self) -> NodeId {
        self.parent
    }

    /// How many document nodes sit directly under the parent for this template.
    #[must_use]
    pub fn top_level_nodes(&self) -> usize {
        self.nodes.iter().map(Mounted::node_count).sum()
    }
}

/// Joins adjacent text nodes, as an HTML parser would, and drops the empty ones between
/// elements. A text that ends up empty still takes a place, so the next evaluation can fill it.
fn normalize<H, V>(nodes: Vec<TemplateNode<H, V>>) -> Vec<TemplateNode<H, V>> {
    let mut out: Vec<TemplateNode<H, V>> = Vec::with_capacity(nodes.len());
    for node in nodes {
        match (out.last_mut(), node) {
            (Some(TemplateNode::Text(text)), TemplateNode::Text(more)) => {
                if text.is_empty() {
                    *text = more;
                } else if !more.is_empty() {
                    text.to_mut().push_str(&more);
                }
            }
            (_, node) => out.push(node),
        }
    }
    out
}

impl<D: TemplateDom, H, V> Writer<'_, D, H, V> {
    /// Patches `old` into `new` under `parent`, with `next` the node after the run (`None` at
    /// the end of the parent). Works from the last node back, so each insert knows the node it
    /// goes before.
    fn patch_list(
        &mut self,
        parent: NodeId,
        mut old: Vec<Mounted>,
        new: Vec<TemplateNode<H, V>>,
        mut next: Option<NodeId>,
    ) -> Result<Vec<Mounted>, D::Error> {
        let new = normalize(new);
        if keyed::is_keyed(&old, &new) {
            return self.patch_keyed(parent, old, new, next);
        }
        while old.len() > new.len() {
            if let Some(gone) = old.pop() {
                self.remove(&gone)?;
            }
        }
        let kept = old.len();
        let mut out = Vec::with_capacity(new.len());
        for (index, node) in new.into_iter().enumerate().rev() {
            let previous = if index < kept { old.pop() } else { None };
            let mounted = match previous {
                Some(previous) => self.patch_node(parent, previous, node, next)?,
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

    fn patch_node(
        &mut self,
        parent: NodeId,
        old: Mounted,
        new: TemplateNode<H, V>,
        next: Option<NodeId>,
    ) -> Result<Mounted, D::Error> {
        match (old, new) {
            (
                Mounted::Element {
                    id,
                    tag,
                    attributes,
                    children,
                },
                TemplateNode::Element(element),
            ) if tag == element.tag => {
                self.patch_attributes(id, &attributes, &element.attributes)?;
                self.listen(id, element.listeners);
                self.slot(&element.attributes, element.view);
                let children = self.patch_list(id, children, element.children, None)?;
                Ok(Mounted::Element {
                    id,
                    tag,
                    attributes: element.attributes,
                    children,
                })
            }
            (Mounted::Text { id, text }, TemplateNode::Text(new)) => {
                if text == new {
                    return Ok(Mounted::Text { id, text });
                }
                let id = match id {
                    Some(node) => {
                        self.dom.apply(DomOp::SetText { node, text: &new })?;
                        self.stats.texts += 1;
                        Some(node)
                    }
                    None => self.insert_text(parent, &new, next)?,
                };
                Ok(Mounted::Text { id, text: new })
            }
            (
                Mounted::Fragment {
                    tag,
                    children,
                    key: _,
                },
                TemplateNode::Fragment(Fragment {
                    tag: new_tag,
                    key,
                    children: new_children,
                }),
            ) if tag == new_tag => {
                let children = self.patch_list(parent, children, new_children, next)?;
                Ok(Mounted::Fragment { tag, key, children })
            }
            (old, new) => {
                self.remove(&old)?;
                self.mount_node(parent, new, next)
            }
        }
    }

    fn patch_attributes(
        &mut self,
        node: NodeId,
        old: &[(Text, Text)],
        new: &[(Text, Text)],
    ) -> Result<(), D::Error> {
        for (name, value) in new {
            let same = old.iter().any(|(n, v)| n == name && v == value);
            if !same {
                self.dom.apply(DomOp::SetAttribute { node, name, value })?;
                self.stats.attributes += 1;
            }
        }
        for (name, _) in old {
            if !new.iter().any(|(n, _)| n == name) {
                self.dom.apply(DomOp::RemoveAttribute { node, name })?;
                self.stats.attributes += 1;
            }
        }
        Ok(())
    }

    fn mount_node(
        &mut self,
        parent: NodeId,
        node: TemplateNode<H, V>,
        next: Option<NodeId>,
    ) -> Result<Mounted, D::Error> {
        match node {
            TemplateNode::Element(element) => self.mount_element(parent, element, next),
            TemplateNode::Text(text) => {
                let id = self.insert_text(parent, &text, next)?;
                Ok(Mounted::Text { id, text })
            }
            TemplateNode::Fragment(fragment) => {
                let children = self.patch_list(parent, Vec::new(), fragment.children, next)?;
                Ok(Mounted::Fragment {
                    tag: fragment.tag,
                    key: fragment.key,
                    children,
                })
            }
        }
    }

    fn mount_element(
        &mut self,
        parent: NodeId,
        element: TemplateElement<H, V>,
        next: Option<NodeId>,
    ) -> Result<Mounted, D::Error> {
        let attributes: Vec<(&str, &str)> = element
            .attributes
            .iter()
            .map(|(n, v)| (n.as_ref(), v.as_ref()))
            .collect();
        let inserted = self.dom.apply(DomOp::InsertElement {
            parent,
            before: next,
            tag: &element.tag,
            attributes: &attributes,
        })?;
        drop(attributes);
        // An adapter that returns no node for an insert broke the port's contract; the element
        // then stands at its parent, which only misplaces later writes.
        let id = inserted.unwrap_or(parent);
        self.stats.inserted += 1;
        self.listen(id, element.listeners);
        self.slot(&element.attributes, element.view);
        let children = self.patch_list(id, Vec::new(), element.children, None)?;
        Ok(Mounted::Element {
            id,
            tag: element.tag,
            attributes: element.attributes,
            children,
        })
    }

    fn insert_text(
        &mut self,
        parent: NodeId,
        text: &str,
        next: Option<NodeId>,
    ) -> Result<Option<NodeId>, D::Error> {
        if text.is_empty() {
            return Ok(None);
        }
        let id = self.dom.apply(DomOp::InsertText {
            parent,
            before: next,
            text,
        })?;
        self.stats.inserted += 1;
        Ok(id)
    }

    fn remove(&mut self, mounted: &Mounted) -> Result<(), D::Error> {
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
            } => {
                self.dom.apply(DomOp::Remove { node: *id })?;
                self.stats.removed += 1;
            }
            Mounted::Text { id: None, text: _ } => {}
            Mounted::Fragment {
                children,
                tag: _,
                key: _,
            } => {
                for child in children {
                    self.remove(child)?;
                }
            }
        }
        Ok(())
    }

    /// Records the native view of a slot element, under the element's `name`.
    fn slot(&mut self, attributes: &[(Text, Text)], view: Option<V>) {
        let Some(view) = view else {
            return;
        };
        if let Some((_, name)) = attributes.iter().find(|(n, _)| n == "name") {
            self.slots.push((name.clone(), view));
        }
    }

    fn listen(&mut self, node: NodeId, listeners: Vec<(Listen, H)>) {
        self.listeners
            .extend(listeners.into_iter().map(|(event, handler)| Listener {
                node,
                event,
                handler,
            }));
    }
}

mod keyed;
#[cfg(test)]
mod tests;
