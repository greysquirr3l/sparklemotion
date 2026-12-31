//! Inserting elements and text at a given place, for templates that patch a document.
//!
//! An element is created with all its attributes at once, as the HTML parser creates it, so a
//! form control's type and value are there when Blitz sets up the control. Every attribute
//! goes through the checks [`set_attribute`](EngineDocument::set_attribute) applies, and every
//! insert through the node, depth and cascade-cost limits.

use std::borrow::Cow;

use blitz_dom::{Attribute, LocalName, QualName, ns};

use crate::application::patch_template::{DomOp, TemplateDom};
use crate::domain::ids::NodeId;

use super::document::EngineDocument;
use super::error::EngineError;
use super::names;
use super::query::{blitz_id, domain_id};

impl EngineDocument {
    /// Inserts a new element with `attributes` under `parent`, before `before` or at the end,
    /// and returns it.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`] (the parent),
    /// [`EngineError::NotAChild`] when `before` is not a child of `parent`,
    /// [`EngineError::InvalidName`] for a bad tag or attribute name, the errors of
    /// [`set_attribute`](Self::set_attribute) for a bad value, or
    /// [`EngineError::LimitExceeded`] when the document is at a limit.
    pub fn insert_element(
        &mut self,
        parent: NodeId,
        before: Option<NodeId>,
        tag: &str,
        attributes: &[(&str, &str)],
    ) -> Result<NodeId, EngineError> {
        let tag = names::tag(tag)?;
        self.element(parent)?;
        self.check_before(parent, before)?;
        self.check_growth(parent, 1)?;
        self.check_siblings(parent)?;
        let mut prepared: Vec<(String, Cow<'_, str>)> = Vec::with_capacity(attributes.len());
        for (name, value) in attributes {
            prepared.push(self.prepare_attribute(&tag, name, value)?);
        }
        // The estimate charges selectors against the element count, so an element the document
        // has not held before can put it over the limit.
        self.work
            .try_raise_elements(self.work.elements().saturating_add(1), &self.limits)?;
        self.mark_layout_stale();
        let attrs: Vec<Attribute> = prepared
            .iter()
            .map(|(name, value)| Attribute {
                name: QualName::new(None, ns!(), LocalName::from(name.as_str())),
                value: value.clone().into_owned(),
            })
            .collect();
        let child = self.guard_mut("insert_element", |doc| {
            let mut edit = doc.mutate();
            let name = QualName::new(None, ns!(html), LocalName::from(tag.as_str()));
            let child = edit.create_element(name, attrs);
            place(&mut edit, parent, before, child);
            domain_id(child)
        })?;
        self.nodes = self.nodes.saturating_add(1);
        for (name, _) in &prepared {
            self.after_attribute_change(child, name)?;
        }
        Ok(child)
    }

    /// Inserts a text node under `parent`, before `before` or at the end, and returns it. Text
    /// under a `<style>` element is scanned like a stylesheet.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`] (the parent),
    /// [`EngineError::NotAChild`] when `before` is not a child of `parent`, or
    /// [`EngineError::LimitExceeded`].
    pub fn insert_text(
        &mut self,
        parent: NodeId,
        before: Option<NodeId>,
        text: &str,
    ) -> Result<NodeId, EngineError> {
        self.limits.check_text(text.len())?;
        self.element(parent)?;
        self.check_before(parent, before)?;
        self.check_growth(parent, 1)?;
        let original = text;
        let mut shimmed = None;
        let text = if self.holds_css(blitz_id(parent)) {
            let sheet = self.shim_checked(original, None)?;
            shimmed = sheet.shimmed;
            self.work.try_add(&sheet.checked.work, &self.limits)?;
            sheet.checked.text.into_owned()
        } else {
            original.to_owned()
        };
        self.mark_layout_stale();
        let child = self.guard_mut("insert_text", |doc| {
            let mut edit = doc.mutate();
            let child = edit.create_text_node(&text);
            place(&mut edit, parent, before, child);
            domain_id(child)
        })?;
        self.nodes = self.nodes.saturating_add(1);
        if let Some(out) = shimmed {
            self.record_sheet(child, original, &out);
        }
        Ok(child)
    }

    /// Moves a node, with everything under it, among its siblings: before `before`, or to the
    /// end of its parent. The node stays in the document, so it keeps its form state and
    /// focus, and no limit changes: the tree has the same nodes at the same depths.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::RootNode`] for a node without a
    /// parent, or [`EngineError::NotAChild`] when `before` is not a sibling of `node`.
    pub fn move_node(&mut self, node: NodeId, before: Option<NodeId>) -> Result<(), EngineError> {
        let parent = self
            .node(node)?
            .parent
            .map(domain_id)
            .ok_or(EngineError::RootNode(node))?;
        self.check_before(parent, before)?;
        if before == Some(node) {
            return Ok(());
        }
        self.mark_layout_stale();
        self.guard_mut("move_node", |doc| {
            let mut edit = doc.mutate();
            place(&mut edit, parent, before, blitz_id(node));
        })
    }

    fn check_before(&self, parent: NodeId, before: Option<NodeId>) -> Result<(), EngineError> {
        let Some(before) = before else {
            return Ok(());
        };
        if self.node(before)?.parent == Some(blitz_id(parent)) {
            Ok(())
        } else {
            Err(EngineError::NotAChild {
                node: before,
                parent,
            })
        }
    }
}

fn place(
    edit: &mut blitz_dom::DocumentMutator<'_>,
    parent: NodeId,
    before: Option<NodeId>,
    child: blitz_dom::NodeId,
) {
    match before {
        Some(before) => edit.insert_nodes_before(blitz_id(before), &[child]),
        None => edit.append_children(blitz_id(parent), &[child]),
    }
}

/// Templates write into the engine document through the same checked calls as the rest of the
/// mutation API.
impl TemplateDom for EngineDocument {
    type Error = EngineError;

    fn apply(&mut self, op: DomOp<'_>) -> Result<Option<NodeId>, EngineError> {
        match op {
            DomOp::InsertElement {
                parent,
                before,
                tag,
                attributes,
            } => self
                .insert_element(parent, before, tag, attributes)
                .map(Some),
            DomOp::InsertText {
                parent,
                before,
                text,
            } => self.insert_text(parent, before, text).map(Some),
            DomOp::SetText { node, text } => self.set_text(node, text).map(|()| None),
            DomOp::SetAttribute { node, name, value } => {
                self.set_attribute(node, name, value).map(|()| None)
            }
            DomOp::RemoveAttribute { node, name } => {
                self.remove_attribute(node, name).map(|()| None)
            }
            DomOp::Remove { node } => self.remove(node).map(|()| None),
            DomOp::Move { node, before } => self.move_node(node, before).map(|()| None),
        }
    }
}
