//! The script-free interaction API. Documents that ship small scripts (class toggles, text
//! from `data-*` attributes, `hidden` toggles, inline style changes) are re-created by calling
//! these from Rust; nothing here runs script.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use blitz_dom::{LocalName, QualName, local_name, ns};

use crate::adapters::secondary::css_shim;
use crate::domain::ids::NodeId;

use super::css_lengths::clamp_css_text;
use super::css_scan;
use super::document::EngineDocument;
use super::error::EngineError;
use super::html_lengths::clamp_attribute_text;
use super::html_scan::{URL_ATTRIBUTES, url_resolves};
use super::limits::{LimitKind, widen};
use super::loader::shorten;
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
        let tag = self
            .element(node)?
            .element_data()
            .map_or_else(String::new, |e| e.name.local.to_string());
        let (name, value) = self.prepare_attribute(&tag, name, value)?;
        self.guard_mut("set_attribute", |doc| {
            doc.mutate()
                .set_attribute(blitz_id(node), attr_name(&name), &value);
        })?;
        self.after_attribute_change(node, &name)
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
        self.guard_mut("remove_attribute", |doc| {
            doc.mutate()
                .clear_attribute(blitz_id(node), attr_name(&name));
        })?;
        self.after_attribute_change(node, &name)
    }

    /// Restyles the `:has()` anchors the change can affect, and keeps a password field's mask in
    /// step with its `value` and `type`.
    pub(super) fn after_attribute_change(
        &mut self,
        node: NodeId,
        name: &str,
    ) -> Result<(), EngineError> {
        if name.eq_ignore_ascii_case("class") || name.eq_ignore_ascii_case("id") {
            self.names_stale.set(true);
        }
        self.restyle_has_anchors(node);
        if name.eq_ignore_ascii_case("value") {
            self.sync_password(node, true)?;
        } else if name.eq_ignore_ascii_case("type") {
            // A new type can give the element a different box, and an editor or none.
            self.mark_layout_stale();
            self.sync_password(node, false)?;
        }
        Ok(())
    }

    /// An attribute of a `tag` element as Blitz should get it: the name checked and in lower
    /// case, and the value checked, shimmed and clamped the way the source scan treats it.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidName`], [`EngineError::LimitExceeded`] or
    /// [`EngineError::UnresolvableUrl`].
    pub(super) fn prepare_attribute<'v>(
        &mut self,
        tag: &str,
        name: &str,
        value: &'v str,
    ) -> Result<(String, Cow<'v, str>), EngineError> {
        let name = names::attribute(name)?;
        self.check_attribute_value(&name, value)?;
        // A `style` value is CSS, so it goes through the shim and its lengths are clamped the
        // way a stylesheet's are, and the legacy length attributes Blitz maps to CSS are
        // clamped the way the source scan clamps them.
        let value = if name.eq_ignore_ascii_case("style") {
            let shimmed = self.shim_inline(value)?;
            Cow::Owned(clamp_css_text(shimmed.as_deref().unwrap_or(value))?)
        } else {
            clamp_attribute_text(tag.as_bytes(), name.as_bytes(), value)
        };
        Ok((name, value))
    }

    /// Checks an attribute value the way the pre-parse scan checks the same attribute in
    /// source: a `style` value is measured against the inline-style limit and scanned as CSS,
    /// and a URL attribute must resolve against the base URL.
    ///
    /// The mutation API is a way around the source scan, so a caller that sets `src` to a URL
    /// Blitz cannot resolve would put the same panic back into the engine.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::LimitExceeded`] when the value is over a limit and
    /// [`EngineError::UnresolvableUrl`] when a URL attribute does not resolve.
    fn check_attribute_value(&self, name: &str, value: &str) -> Result<(), EngineError> {
        if name.eq_ignore_ascii_case("style") {
            self.limits
                .check(LimitKind::InlineStyleBytes, widen(value.len()))?;
            // A style attribute holds declarations, so there is no `@import` to look for; the
            // scan holds the value to the nesting and block limits.
            super::css_scan::scan_declarations(value, &self.limits)?;
        }
        if URL_ATTRIBUTES
            .iter()
            .any(|attr| name.as_bytes().eq_ignore_ascii_case(attr))
            && !url_resolves(value, &self.base)
        {
            return Err(EngineError::UnresolvableUrl {
                attribute: name.to_owned(),
                url: shorten(value),
            });
        }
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
    /// A property the engine drops (`accent-color`, `field-sizing`) or a value that calls
    /// `anchor()` is set as `--sparklemotion-<property>` instead, as the CSS shim moves it in a
    /// stylesheet, so the value reaches the computed style for Sparklemotion to read.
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
        self.limits
            .check(LimitKind::InlineStyleBytes, widen(value.len()))?;
        let declarations = if self.shim.is_some() {
            css_shim::inline_declarations(property, value)
        } else {
            vec![(property.to_owned(), value.to_owned())]
        };
        // Checked first, so an invalid value writes nothing.
        let mut checked = Vec::with_capacity(declarations.len());
        for (name, value) in declarations {
            if !self.declaration_is_valid(&name, &value) {
                return Err(EngineError::InvalidDeclaration {
                    node,
                    property: name,
                    value,
                });
            }
            // The same clamp the source scan applies: a length past what float layout can
            // carry makes Parley panic during the next resolve.
            checked.push((name, clamp_css_text(&value)?));
        }
        if property.eq_ignore_ascii_case("font-optical-sizing") {
            self.note_optical_sizing();
        }
        self.guard_mut("set_style_property", |doc| {
            let mut edit = doc.mutate();
            for (name, value) in &checked {
                edit.set_style_property(blitz_id(node), name, value);
            }
        })
    }

    /// Removes one inline style property, and whatever
    /// [`set_style_property`](Self::set_style_property) wrote in its place (`--sparklemotion-<property>`,
    /// or the reset after a `font` shorthand).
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
        let names = if self.shim.is_some() {
            css_shim::inline_names(property)
        } else {
            vec![property.to_owned()]
        };
        self.guard_mut("remove_style_property", |doc| {
            let mut edit = doc.mutate();
            for name in &names {
                edit.remove_style_property(blitz_id(node), name);
            }
        })
    }

    /// Replaces the children of an element with one text node, or sets the content of a text
    /// node, like `textContent = ...`. The text is never parsed as markup.
    ///
    /// The text of a `<style>` element is CSS, so it is scanned like a stylesheet: a rule
    /// that crosses a limit is refused, and an `@import` that names no usable target is cut
    /// out and reported through [`take_resource_errors`](EngineDocument::take_resource_errors).
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::LimitExceeded`], or
    /// [`EngineError::EnginePanic`].
    pub fn set_text(&mut self, node: NodeId, text: &str) -> Result<(), EngineError> {
        self.limits.check_text(text.len())?;
        let is_element = self.node(node)?.is_element();
        let id = blitz_id(node);
        // An element's children are dropped before the new text node is added, so the count
        // can rise by one at most; the dropped ones are subtracted afterwards.
        let dropped = if is_element {
            self.limits
                .check(LimitKind::NodeCount, widen(self.nodes.saturating_add(1)))?;
            self.limits.check(
                LimitKind::DomDepth,
                widen(self.depth_of(node)?.saturating_add(1)),
            )?;
            self.descendants(id)
        } else {
            0
        };
        let original = text;
        let mut shimmed = None;
        let text = if self.holds_css(id) {
            let old = css_scan::selector_work_of(&self.node(node)?.text_content(), &self.limits);
            // The old text nodes of an element go away, so their sheets stop counting against
            // the document's CSS budget.
            let replaced = if is_element {
                self.forget_nodes(&self.subtree_ids(id, false));
                None
            } else {
                Some(node)
            };
            let sheet = self.shim_checked(original, replaced)?;
            shimmed = sheet.shimmed;
            self.work
                .try_replace(&old, &sheet.checked.work, &self.limits)?;
            sheet.checked.text.into_owned()
        } else {
            original.to_owned()
        };
        self.mark_layout_stale();
        let sheet_node = self.guard_mut("set_text", |doc| {
            let mut edit = doc.mutate();
            if is_element {
                edit.remove_and_drop_all_children(id);
                if text.is_empty() {
                    None
                } else {
                    let child = edit.create_text_node(&text);
                    edit.append_children(id, &[child]);
                    Some(domain_id(child))
                }
            } else {
                edit.set_node_text(id, &text);
                Some(node)
            }
        })?;
        if is_element {
            self.nodes = self
                .nodes
                .saturating_sub(dropped)
                .saturating_add(usize::from(!text.is_empty()));
        }
        if let (Some(out), Some(sheet)) = (shimmed, sheet_node) {
            self.record_sheet(sheet, original, &out);
        }
        Ok(())
    }

    /// The ids of the nodes under `id`, and `id` itself when `include_self` is set. Empty when
    /// the shim tracks nothing, since only the shim needs them.
    fn subtree_ids(&self, id: blitz_dom::NodeId, include_self: bool) -> BTreeSet<NodeId> {
        let mut ids = BTreeSet::new();
        if !self.tracks_nodes() {
            return ids;
        }
        if include_self {
            ids.insert(domain_id(id));
        }
        let mut stack: Vec<blitz_dom::NodeId> = self
            .doc
            .get_node(id)
            .into_iter()
            .flat_map(|n| n.children.iter().copied())
            .collect();
        while let Some(next) = stack.pop() {
            ids.insert(domain_id(next));
            if let Some(node) = self.doc.get_node(next) {
                stack.extend(node.children.iter().copied());
            }
        }
        ids
    }

    /// True when the text under this node is a stylesheet: a `<style>` element, or a text
    /// node inside one.
    pub(super) fn holds_css(&self, id: blitz_dom::NodeId) -> bool {
        let is_style = |id: blitz_dom::NodeId| {
            self.doc
                .get_node(id)
                .and_then(|n| n.element_data())
                .is_some_and(|e| e.name.local == local_name!("style"))
        };
        is_style(id)
            || self
                .doc
                .get_node(id)
                .and_then(|n| n.parent)
                .is_some_and(is_style)
    }

    /// The number of nodes under `id`, not counting `id`.
    fn descendants(&self, id: blitz_dom::NodeId) -> usize {
        let mut count = 0_usize;
        let mut stack: Vec<blitz_dom::NodeId> = self
            .doc
            .get_node(id)
            .into_iter()
            .flat_map(|n| n.children.iter().copied())
            .collect();
        while let Some(next) = stack.pop() {
            count = count.saturating_add(1);
            if let Some(node) = self.doc.get_node(next) {
                stack.extend(node.children.iter().copied());
            }
        }
        count
    }

    /// Appends a new empty element to a parent and returns it.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`] (the parent),
    /// [`EngineError::InvalidName`] for a bad tag name, or [`EngineError::LimitExceeded`]
    /// when the document is at its node or depth limit.
    pub fn append_element(&mut self, parent: NodeId, tag: &str) -> Result<NodeId, EngineError> {
        self.insert_element(parent, None, tag, &[])
    }

    /// Appends a text node to a parent and returns it. Text appended under a `<style>`
    /// element is scanned like a stylesheet.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`] (the parent), or
    /// [`EngineError::LimitExceeded`].
    pub fn append_text(&mut self, parent: NodeId, text: &str) -> Result<NodeId, EngineError> {
        self.insert_text(parent, None, text)
    }

    /// Checks that adding `count` nodes under `parent` stays inside the node and depth
    /// limits. The mutation API is a way around the pre-parse scan, so a caller that keeps
    /// appending would otherwise grow the tree without bound.
    pub(super) fn check_growth(&self, parent: NodeId, count: usize) -> Result<(), EngineError> {
        self.limits.check(
            LimitKind::NodeCount,
            widen(self.nodes.saturating_add(count)),
        )?;
        let depth = self.depth_of(parent)?;
        self.limits
            .check(LimitKind::DomDepth, widen(depth.saturating_add(count)))?;
        Ok(())
    }

    /// Holds the widest sibling run to the cascade-cost estimate: adding one more element under
    /// `parent` is refused when it would put the estimate over [`LimitKind::SelectorWork`].
    pub(super) fn check_siblings(&self, parent: NodeId) -> Result<(), EngineError> {
        let children = &self.node(parent)?.children;
        // Counting the element children is linear, so it only runs when the cheap count of all
        // children could be a new high.
        if children.len().saturating_add(1) > self.work.siblings() {
            let elements = children
                .iter()
                .filter(|c| {
                    self.doc
                        .get_node(**c)
                        .is_some_and(blitz_dom::Node::is_element)
                })
                .count();
            self.work
                .try_raise_siblings(elements.saturating_add(1), &self.limits)?;
        }
        Ok(())
    }

    /// The depth of a node, counting the root element as 1, so `<html><body><div>` puts the
    /// `div` at 3.
    fn depth_of(&self, node: NodeId) -> Result<usize, EngineError> {
        let mut depth = 0_usize;
        let mut current = self.node(node)?.parent;
        while let Some(id) = current {
            depth += 1;
            current = self.doc.get_node(id).and_then(|n| n.parent);
        }
        Ok(depth)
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
        let gone = self.descendants(id).saturating_add(1);
        let forgotten = self.subtree_ids(id, true);
        self.mark_layout_stale();
        self.guard_mut("remove", |doc| doc.mutate().remove_and_drop_node(id))?;
        self.nodes = self.nodes.saturating_sub(gone);
        // Blitz reuses the ids of dropped nodes, so the shim must not keep them.
        self.forget_nodes(&forgotten);
        Ok(())
    }
}
