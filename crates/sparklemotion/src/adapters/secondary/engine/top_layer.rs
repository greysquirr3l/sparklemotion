//! The top layer: open popovers and modal dialogs, painted above everything else in the order
//! they opened, outside the clips and stacking contexts of their ancestors.
//!
//! The state lives here and in mirror attributes the CSS shim's selectors match:
//! `data-sparklemotion-popover-open` for `:popover-open`, `data-sparklemotion-open` for `:open`, and
//! `data-sparklemotion-modal` for a modal `<dialog>`. A modal dialog gets an `<sparklemotion-backdrop>` element
//! right after it, which the shim's `::backdrop` rewrite (`X + sparklemotion-backdrop`) styles; it sits in
//! the top layer just under its dialog. The user-agent rules are in `shim.rs`.

use crate::domain::ids::NodeId;

use super::document::EngineDocument;
use super::error::EngineError;

/// The attribute mirroring `:popover-open`.
pub(super) const POPOVER_OPEN: &str = "data-sparklemotion-popover-open";
/// The attribute mirroring `:open`.
pub(super) const OPEN: &str = "data-sparklemotion-open";
/// The attribute of a dialog opened with `show_modal`.
const MODAL: &str = "data-sparklemotion-modal";
/// The element standing for a modal dialog's `::backdrop`.
const BACKDROP: &str = "sparklemotion-backdrop";

/// What `popovertargetaction` asks of the popover a button controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopoverAction {
    /// Open it when closed, close it when open (the default).
    Toggle,
    /// Open it.
    Show,
    /// Close it.
    Hide,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    /// `popover` or `popover=auto`: one open at a time, closed by a click outside and Escape.
    AutoPopover,
    /// `popover=manual`: closed only by script, here by Rust.
    ManualPopover,
    /// A dialog opened with `show_modal`, and its backdrop.
    Modal { backdrop: NodeId },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    node: NodeId,
    kind: Kind,
    /// The button that opened it, its implicit anchor.
    invoker: Option<NodeId>,
}

/// The open top-layer elements, oldest first.
#[derive(Debug, Default)]
pub(super) struct TopLayer {
    entries: Vec<Entry>,
}

impl TopLayer {
    /// The button that opened `node`, if a button did.
    pub(super) fn invoker(&self, node: NodeId) -> Option<NodeId> {
        self.entries
            .iter()
            .find(|e| e.node == node)
            .and_then(|e| e.invoker)
    }
}

impl EngineDocument {
    /// The top layer in paint order: each open popover, and each modal dialog after its
    /// backdrop, oldest first.
    #[must_use]
    pub fn top_layer(&self) -> Vec<NodeId> {
        let mut out = Vec::with_capacity(self.top_layer.entries.len());
        for entry in &self.top_layer.entries {
            if let Kind::Modal { backdrop } = entry.kind {
                out.push(backdrop);
            }
            out.push(entry.node);
        }
        out
    }

    /// True when `node` is an open popover.
    #[must_use]
    pub fn is_popover_open(&self, node: NodeId) -> bool {
        self.top_layer.entries.iter().any(|e| e.node == node)
    }

    fn popover_kind(&self, node: NodeId) -> Result<Kind, EngineError> {
        match self.attribute(node, "popover")? {
            Some(value) if value.eq_ignore_ascii_case("manual") => Ok(Kind::ManualPopover),
            Some(_) => Ok(Kind::AutoPopover),
            None => Err(EngineError::WrongElement {
                node,
                expected: "a popover",
            }),
        }
    }

    /// True when `inner` is `outer` or inside it.
    fn contains(&self, outer: NodeId, inner: NodeId) -> bool {
        let mut current = Some(inner);
        while let Some(node) = current {
            if node == outer {
                return true;
            }
            current = self.parent_element(node);
        }
        false
    }

    /// Opens a popover, like `showPopover()`; `invoker` is the button that asked, its implicit
    /// anchor. Opening an auto popover closes the other auto popovers that do not hold it.
    /// Returns false when it was already open.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::WrongElement`] for an element without a `popover` attribute.
    pub fn show_popover(
        &mut self,
        node: NodeId,
        invoker: Option<NodeId>,
    ) -> Result<bool, EngineError> {
        let kind = self.popover_kind(node)?;
        if self.is_popover_open(node) {
            return Ok(false);
        }
        if kind == Kind::AutoPopover {
            let others: Vec<NodeId> = self
                .top_layer
                .entries
                .iter()
                .filter(|e| e.kind == Kind::AutoPopover && !self.contains(e.node, node))
                .map(|e| e.node)
                .collect();
            for other in others {
                self.hide_popover(other)?;
            }
        }
        self.set_attribute(node, POPOVER_OPEN, "")?;
        self.top_layer.entries.push(Entry {
            node,
            kind,
            invoker,
        });
        Ok(true)
    }

    /// Closes a popover, like `hidePopover()`. Returns false when it was not open.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`] for a node that is gone.
    pub fn hide_popover(&mut self, node: NodeId) -> Result<bool, EngineError> {
        if !self.is_popover_open(node) {
            return Ok(false);
        }
        self.top_layer.entries.retain(|e| e.node != node);
        self.remove_attribute(node, POPOVER_OPEN)?;
        self.release_anchored(node)?;
        Ok(true)
    }

    /// Opens or closes a popover as `action` asks. Returns whether it is open afterwards.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::WrongElement`] for an element without a `popover` attribute.
    pub fn act_on_popover(
        &mut self,
        node: NodeId,
        action: PopoverAction,
        invoker: Option<NodeId>,
    ) -> Result<bool, EngineError> {
        let open = self.is_popover_open(node);
        match (action, open) {
            (PopoverAction::Show, _) | (PopoverAction::Toggle, false) => {
                self.show_popover(node, invoker)?;
                Ok(true)
            }
            (PopoverAction::Hide, _) | (PopoverAction::Toggle, true) => {
                self.hide_popover(node)?;
                Ok(false)
            }
        }
    }

    /// The popover that a press on `target` controls, through the nearest button around it
    /// with a `popovertarget`, with the button and its action.
    #[must_use]
    pub fn popover_invoker(&self, target: NodeId) -> Option<(NodeId, NodeId, PopoverAction)> {
        let mut current = Some(target);
        while let Some(node) = current {
            if let Ok(Some(id)) = self.attribute(node, "popovertarget")
                && let Some(popover) = self.element_by_id(&id)
                && self.popover_kind(popover).is_ok()
            {
                let action = match self.attribute(node, "popovertargetaction").ok().flatten() {
                    Some(a) if a.eq_ignore_ascii_case("show") => PopoverAction::Show,
                    Some(a) if a.eq_ignore_ascii_case("hide") => PopoverAction::Hide,
                    _ => PopoverAction::Toggle,
                };
                return Some((popover, node, action));
            }
            current = self.parent_element(node);
        }
        None
    }

    /// A press at `target` (or outside every element): an invoker opens or closes its
    /// popover; otherwise the auto popovers that do not hold `target` close, as a click outside
    /// a popover dismisses it. Returns true when the top layer changed.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`] for a node that is gone.
    pub fn press_for_popovers(&mut self, target: Option<NodeId>) -> Result<bool, EngineError> {
        if let Some(target) = target
            && let Some((popover, invoker, action)) = self.popover_invoker(target)
        {
            let before = self.is_popover_open(popover);
            let after = self.act_on_popover(popover, action, Some(invoker))?;
            return Ok(before != after);
        }
        let dismissed: Vec<NodeId> = self
            .top_layer
            .entries
            .iter()
            .filter(|e| e.kind == Kind::AutoPopover)
            .filter(|e| target.is_none_or(|t| !self.contains(e.node, t)))
            .map(|e| e.node)
            .collect();
        for popover in &dismissed {
            self.hide_popover(*popover)?;
        }
        Ok(!dismissed.is_empty())
    }

    /// Escape: closes the newest auto popover or modal dialog. Returns true when one closed.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`] for a node that is gone.
    pub fn dismiss_top(&mut self) -> Result<bool, EngineError> {
        let Some(entry) = self
            .top_layer
            .entries
            .iter()
            .rev()
            .find(|e| e.kind != Kind::ManualPopover)
            .cloned()
        else {
            return Ok(false);
        };
        match entry.kind {
            Kind::Modal { backdrop: _ } => self.close_dialog(entry.node)?,
            Kind::AutoPopover | Kind::ManualPopover => {
                self.hide_popover(entry.node)?;
            }
        }
        Ok(true)
    }

    /// Opens a `<dialog>` as a modal, like `showModal()`: in the top layer, with a backdrop.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::WrongElement`] for an element that is not a `<dialog>`.
    pub fn show_modal(&mut self, dialog: NodeId) -> Result<(), EngineError> {
        if self.tag_name(dialog)? != "dialog" {
            return Err(EngineError::WrongElement {
                node: dialog,
                expected: "a <dialog>",
            });
        }
        if self.is_popover_open(dialog) {
            return Ok(());
        }
        let parent = self
            .parent_element(dialog)
            .ok_or(EngineError::NodeNotFound(dialog))?;
        let next = self.next_sibling(dialog);
        let backdrop = self.insert_element(parent, next, BACKDROP, &[])?;
        self.set_attribute(dialog, "open", "")?;
        self.set_attribute(dialog, MODAL, "")?;
        self.set_attribute(dialog, OPEN, "")?;
        self.top_layer.entries.push(Entry {
            node: dialog,
            kind: Kind::Modal { backdrop },
            invoker: None,
        });
        Ok(())
    }

    /// Closes a `<dialog>`, like `close()`, modal or not.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`] for a node that is gone.
    pub fn close_dialog(&mut self, dialog: NodeId) -> Result<(), EngineError> {
        let entry = self
            .top_layer
            .entries
            .iter()
            .position(|e| e.node == dialog)
            .map(|at| self.top_layer.entries.remove(at));
        if let Some(Entry {
            kind: Kind::Modal { backdrop },
            node: _,
            invoker: _,
        }) = entry
        {
            self.remove(backdrop)?;
        }
        self.remove_attribute(dialog, "open")?;
        self.remove_attribute(dialog, MODAL)?;
        self.remove_attribute(dialog, OPEN)?;
        self.release_anchored(dialog)?;
        Ok(())
    }

    /// Drops top-layer entries whose element left the document.
    pub(super) fn prune_top_layer(&mut self) {
        let alive: Vec<bool> = self
            .top_layer
            .entries
            .iter()
            .map(|e| self.tag_name(e.node).is_ok())
            .collect();
        let mut alive = alive.into_iter();
        self.top_layer
            .entries
            .retain(|_| alive.next().unwrap_or(false));
    }

    /// Mirrors `open` on `<details>` and `<dialog>` into `data-sparklemotion-open` for `:open`. A modal
    /// dialog keeps its own.
    pub(super) fn mirror_open(&mut self) -> Result<(), EngineError> {
        for node in self.query_selector_all("details[open], dialog[open]")? {
            if self.attribute(node, OPEN)?.is_none() {
                self.set_attribute(node, OPEN, "")?;
            }
        }
        for node in self.query_selector_all(&format!("[{OPEN}]:not([open])"))? {
            self.remove_attribute(node, OPEN)?;
        }
        Ok(())
    }
}

impl EngineDocument {
    /// Every node inside the top layer: each top-layer element and all its descendants.
    #[must_use]
    pub fn top_layer_nodes(&self) -> std::collections::HashSet<NodeId> {
        let roots = self.top_layer();
        if roots.is_empty() {
            return std::collections::HashSet::new();
        }
        self.guard("top_layer_nodes", |doc| {
            let mut out = std::collections::HashSet::new();
            let mut stack: Vec<blitz_dom::NodeId> =
                roots.iter().map(|n| super::query::blitz_id(*n)).collect();
            while let Some(id) = stack.pop() {
                if out.insert(super::query::domain_id(id))
                    && let Some(node) = doc.get_node(id)
                {
                    stack.extend(node.children.iter().copied());
                }
            }
            out
        })
        .unwrap_or_default()
    }
}
