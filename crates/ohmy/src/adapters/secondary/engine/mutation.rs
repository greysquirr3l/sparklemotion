//! The script-free interaction API. Documents that ship small scripts (class toggles, text
//! from `data-*` attributes, `hidden` toggles, inline style changes) are re-created by calling
//! these from Rust; nothing here runs script.

use std::collections::BTreeMap;

use blitz_dom::{LocalName, QualName, local_name, ns};

use crate::domain::ids::NodeId;

use super::document::EngineDocument;
use super::error::EngineError;
use super::names;
use super::query::{blitz_id, domain_id};

fn attr_name(name: &str) -> QualName {
    QualName::new(None, ns!(), LocalName::from(name))
}

impl EngineDocument {
    /// The value of an attribute, or `None` when the element does not have it.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`], or
    /// [`EngineError::InvalidName`].
    pub fn attribute(&self, node: NodeId, name: &str) -> Result<Option<String>, EngineError> {
        let name = names::attribute(name)?;
        let element = self.element(node)?;
        Ok(element
            .attr(LocalName::from(name.as_str()))
            .map(str::to_owned))
    }

    /// Sets an attribute. Prefer [`set_style_property`](Self::set_style_property) over writing
    /// `style` here: it validates the declaration.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`], or
    /// [`EngineError::InvalidName`].
    pub fn set_attribute(
        &mut self,
        node: NodeId,
        name: &str,
        value: &str,
    ) -> Result<(), EngineError> {
        let name = names::attribute(name)?;
        self.element(node)?;
        self.doc
            .mutate()
            .set_attribute(blitz_id(node), attr_name(&name), value);
        Ok(())
    }

    /// Removes an attribute. Removing one the element does not have is not an error.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`], or
    /// [`EngineError::InvalidName`].
    pub fn remove_attribute(&mut self, node: NodeId, name: &str) -> Result<(), EngineError> {
        let name = names::attribute(name)?;
        self.element(node)?;
        self.doc
            .mutate()
            .clear_attribute(blitz_id(node), attr_name(&name));
        Ok(())
    }

    /// Toggles a boolean attribute such as `hidden`, like `toggleAttribute`. `force` of
    /// `Some(true)` or `Some(false)` sets or removes it. Returns whether it is now present.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`], or
    /// [`EngineError::InvalidName`].
    pub fn toggle_attribute(
        &mut self,
        node: NodeId,
        name: &str,
        force: Option<bool>,
    ) -> Result<bool, EngineError> {
        let present = self.attribute(node, name)?.is_some();
        let want = force.unwrap_or(!present);
        if want && !present {
            self.set_attribute(node, name, "")?;
        } else if !want && present {
            self.remove_attribute(node, name)?;
        }
        Ok(want)
    }

    /// The `data-*` attributes of an element, keyed by the part after `data-` as written
    /// (`data-user-name` is `user-name`).
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`] or [`EngineError::NotAnElement`].
    pub fn dataset(&self, node: NodeId) -> Result<BTreeMap<String, String>, EngineError> {
        let element = self.element(node)?;
        let attrs = element.attrs().unwrap_or_default();
        Ok(attrs
            .iter()
            .filter_map(|a| {
                let key = a.name.local.strip_prefix("data-")?;
                Some((key.to_owned(), a.value.clone()))
            })
            .collect())
    }

    /// One `data-*` value. The key may be written `userName` as in script or `user-name` as in
    /// markup.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`], or
    /// [`EngineError::InvalidName`].
    pub fn data(&self, node: NodeId, key: &str) -> Result<Option<String>, EngineError> {
        self.attribute(node, &format!("data-{}", names::kebab(key)))
    }

    /// The class tokens of an element, in order.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`] or [`EngineError::NotAnElement`].
    pub fn classes(&self, node: NodeId) -> Result<Vec<String>, EngineError> {
        let element = self.element(node)?;
        Ok(element
            .attr(local_name!("class"))
            .unwrap_or_default()
            .split_ascii_whitespace()
            .map(str::to_owned)
            .collect())
    }

    /// True when the element has the class.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`], or
    /// [`EngineError::InvalidName`].
    pub fn has_class(&self, node: NodeId, class: &str) -> Result<bool, EngineError> {
        let class = names::class(class)?;
        Ok(self.classes(node)?.iter().any(|c| c == class))
    }

    /// Adds a class if it is not there.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`], or
    /// [`EngineError::InvalidName`].
    pub fn add_class(&mut self, node: NodeId, class: &str) -> Result<(), EngineError> {
        self.toggle_class(node, class, Some(true)).map(drop)
    }

    /// Removes a class if it is there.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`], or
    /// [`EngineError::InvalidName`].
    pub fn remove_class(&mut self, node: NodeId, class: &str) -> Result<(), EngineError> {
        self.toggle_class(node, class, Some(false)).map(drop)
    }

    /// Toggles a class like `classList.toggle`; `force` sets it on or off. Returns whether
    /// the class is now present. A change is only written when it changes the class list.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`], or
    /// [`EngineError::InvalidName`].
    pub fn toggle_class(
        &mut self,
        node: NodeId,
        class: &str,
        force: Option<bool>,
    ) -> Result<bool, EngineError> {
        let class = names::class(class)?;
        let mut classes = self.classes(node)?;
        let present = classes.iter().any(|c| c == class);
        let want = force.unwrap_or(!present);
        if want && !present {
            classes.push(class.to_owned());
        } else if !want && present {
            classes.retain(|c| c != class);
        } else {
            return Ok(want);
        }
        self.set_attribute(node, "class", &classes.join(" "))?;
        Ok(want)
    }

    /// Sets one inline style property, as `element.style.setProperty` does. The value is
    /// parsed by the engine and rejected when it is not valid for the property.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidName`] for a malformed name and
    /// [`EngineError::InvalidDeclaration`] for a value the engine does not accept.
    pub fn set_style_property(
        &mut self,
        node: NodeId,
        property: &str,
        value: &str,
    ) -> Result<(), EngineError> {
        names::property(property)?;
        self.element(node)?;
        if !self.doc.css_declaration_is_valid(property, value) {
            return Err(EngineError::InvalidDeclaration {
                node,
                property: property.to_owned(),
                value: value.to_owned(),
            });
        }
        self.doc
            .mutate()
            .set_style_property(blitz_id(node), property, value);
        Ok(())
    }

    /// Removes one inline style property.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`], or
    /// [`EngineError::InvalidName`].
    pub fn remove_style_property(
        &mut self,
        node: NodeId,
        property: &str,
    ) -> Result<(), EngineError> {
        names::property(property)?;
        self.element(node)?;
        self.doc
            .mutate()
            .remove_style_property(blitz_id(node), property);
        Ok(())
    }

    /// Replaces the children of an element with one text node, or sets the content of a text
    /// node, like `textContent = ...`. The text is never parsed as markup.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`] or [`EngineError::TooLarge`].
    pub fn set_text(&mut self, node: NodeId, text: &str) -> Result<(), EngineError> {
        self.limits.check_text("text", text.len())?;
        let is_element = self.node(node)?.is_element();
        let id = blitz_id(node);
        let mut edit = self.doc.mutate();
        if is_element {
            edit.remove_and_drop_all_children(id);
            if !text.is_empty() {
                let child = edit.create_text_node(text);
                edit.append_children(id, &[child]);
            }
        } else {
            edit.set_node_text(id, text);
        }
        Ok(())
    }

    /// Appends a new empty element to a parent and returns it.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`] (the parent), or
    /// [`EngineError::InvalidName`] for a bad tag name.
    pub fn append_element(&mut self, parent: NodeId, tag: &str) -> Result<NodeId, EngineError> {
        let tag = names::tag(tag)?;
        self.element(parent)?;
        let mut edit = self.doc.mutate();
        let name = QualName::new(None, ns!(html), LocalName::from(tag.as_str()));
        let child = edit.create_element(name, Vec::new());
        edit.append_children(blitz_id(parent), &[child]);
        Ok(domain_id(child))
    }

    /// Appends a text node to a parent and returns it.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`] (the parent), or
    /// [`EngineError::TooLarge`].
    pub fn append_text(&mut self, parent: NodeId, text: &str) -> Result<NodeId, EngineError> {
        self.limits.check_text("text", text.len())?;
        self.element(parent)?;
        let mut edit = self.doc.mutate();
        let child = edit.create_text_node(text);
        edit.append_children(blitz_id(parent), &[child]);
        Ok(domain_id(child))
    }

    /// Removes a node and everything under it. Their ids stop resolving.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], or [`EngineError::RootNode`] for the document
    /// node and the root element.
    pub fn remove(&mut self, node: NodeId) -> Result<(), EngineError> {
        self.node(node)?;
        let id = blitz_id(node);
        let is_root = id == self.doc.root_node().id
            || self
                .doc
                .try_root_element()
                .is_some_and(|root| root.id == id);
        if is_root {
            return Err(EngineError::RootNode(node));
        }
        self.doc.mutate().remove_and_drop_node(id);
        Ok(())
    }
}
