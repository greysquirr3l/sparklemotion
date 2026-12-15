//! Dynamic state the host supplies: element states and custom properties.
//!
//! The engine does not watch the pointer or keyboard. The host decides what is hovered,
//! pressed, focused, or checked and says so here; the next resolve restyles only what the
//! change affects.

use stylo_dom::ElementState as Flag;

use crate::domain::element_state::ElementState;
use crate::domain::ids::NodeId;

use super::document::EngineDocument;
use super::error::EngineError;
use super::names;
use super::query::blitz_id;

const fn flag(state: ElementState) -> Flag {
    match state {
        ElementState::Hover => Flag::HOVER,
        ElementState::Active => Flag::ACTIVE,
        ElementState::Focus => Flag::FOCUS,
        ElementState::FocusVisible => Flag::FOCUSRING,
        ElementState::Checked => Flag::CHECKED,
        ElementState::Disabled => Flag::DISABLED,
    }
}

impl EngineDocument {
    /// Turns an element state on or off.
    ///
    /// `:hover`, `:active`, `:focus`, `:checked` and `:disabled` follow the state in the next
    /// resolve. Blitz beta.4 never matches `:focus-visible` or `:focus-within`, so the CSS shim
    /// rewrites them to attribute selectors and this mirrors the state into the attributes:
    /// `Focus` sets `data-sparklemotion-focus-within` on the element and every ancestor (and clears it
    /// from those that no longer contain a focused element), and `FocusVisible` sets
    /// `data-sparklemotion-focus-visible` on the element. A document that reads CSS raw gets no mirror
    /// attributes.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`], or
    /// [`EngineError::StateNotApplicable`] for `Disabled` on an element that cannot be
    /// disabled.
    pub fn set_state(
        &mut self,
        node: NodeId,
        state: ElementState,
        on: bool,
    ) -> Result<(), EngineError> {
        let element = self.element(node)?;
        let can_disable = element
            .element_data()
            .is_some_and(blitz_dom::ElementData::can_be_disabled);
        if state == ElementState::Disabled && !can_disable {
            return Err(EngineError::StateNotApplicable { node, state });
        }
        let bit = flag(state);
        // `Checked` and `Disabled` change validity.
        self.touch_forms();
        self.doc.snapshot_node_and(blitz_id(node), bit, |n| {
            if let Some(data) = n.element_data_mut() {
                match state {
                    ElementState::Disabled => {
                        data.element_state.set(Flag::DISABLED, on);
                        data.element_state.set(Flag::ENABLED, !on);
                    }
                    ElementState::Checked if data.checkbox_input_checked().is_some() => {
                        data.set_checkbox_input_checked(on);
                    }
                    _ => data.element_state.set(bit, on),
                }
            }
            n.mark_ancestors_dirty();
        });
        self.restyle_has_anchors(node);
        match state {
            ElementState::Focus => {
                self.mirror_focus(node, on)?;
                // A text control shows the focus ring whenever it has the focus: Chrome
                // matches `:focus-visible` on a text field that is focused, however the
                // focus came to it.
                if self.is_text_field(node) {
                    self.set_state(node, ElementState::FocusVisible, on)?;
                }
                Ok(())
            }
            ElementState::FocusVisible => self.mirror_state(node, state.pseudo_class(), on),
            ElementState::Hover
            | ElementState::Active
            | ElementState::Checked
            | ElementState::Disabled => Ok(()),
        }
    }

    /// True when the element is in the state.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`] or [`EngineError::NotAnElement`].
    pub fn has_state(&self, node: NodeId, state: ElementState) -> Result<bool, EngineError> {
        Ok(self
            .element(node)?
            .element_data()
            .is_some_and(|d| d.element_state.contains(flag(state))))
    }

    /// Sets a `--custom-property` on an element, for theming from Rust. Set it on the root
    /// element to affect the whole document. The value is parsed by the engine.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidName`] when `name` is not `--something`, and the errors
    /// of [`set_style_property`](Self::set_style_property).
    pub fn set_custom_property(
        &mut self,
        node: NodeId,
        name: &str,
        value: &str,
    ) -> Result<(), EngineError> {
        names::custom_property(name)?;
        self.set_style_property(node, name, value)
    }

    /// Removes a custom property set with [`set_custom_property`](Self::set_custom_property).
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidName`], [`EngineError::NodeNotFound`], or
    /// [`EngineError::NotAnElement`].
    pub fn remove_custom_property(&mut self, node: NodeId, name: &str) -> Result<(), EngineError> {
        names::custom_property(name)?;
        self.remove_style_property(node, name)
    }
}

/// Selector flag bits Stylo sets on an element that anchors a `:has()`: as the subject of its
/// selector, and anywhere else in it.
const HAS_SUBJECT: usize = 1 << 6;
const HAS_NON_SUBJECT: usize = 1 << 7;

impl EngineDocument {
    /// Restyles the elements that anchor a `:has()` the change at `node` can affect: its
    /// ancestors, and the earlier siblings of it and of each ancestor (`.a:has(+ .b:hover)`,
    /// `.a:has(~ * .b)`). Blitz snapshots only the element that changed, so those would not
    /// match again otherwise. Only flagged anchors are touched: the anchor itself when it is the
    /// subject, its subtree when the `:has()` sits earlier in the selector.
    pub(super) fn restyle_has_anchors(&mut self, node: NodeId) {
        use style::invalidation::element::restyle_hints::RestyleHint;

        let hint_for = |n: &blitz_dom::Node| {
            let flags = if n.is_element() {
                n.selector_flags().get().bits()
            } else {
                0
            };
            if flags & HAS_NON_SUBJECT != 0 {
                Some(RestyleHint::restyle_subtree())
            } else if flags & HAS_SUBJECT != 0 {
                Some(RestyleHint::RESTYLE_SELF)
            } else {
                None
            }
        };
        let mut hints = Vec::new();
        let mut level = Some(blitz_id(node));
        let mut steps = 0_usize;
        while let Some(id) = level {
            steps = steps.saturating_add(1);
            if steps > self.limits.max_dom_depth {
                break;
            }
            let Some(here) = self.doc.get_node(id) else {
                break;
            };
            let parent = here.parent;
            if id != blitz_id(node)
                && let Some(hint) = hint_for(here)
            {
                hints.push((id, hint));
            }
            // Earlier siblings, which a `+` or `~` inside a `:has()` can reach from here.
            if let Some(siblings) = parent.and_then(|p| self.doc.get_node(p)) {
                for &sibling in siblings.children.iter().take_while(|&&s| s != id) {
                    if let Some(hint) = self.doc.get_node(sibling).and_then(hint_for) {
                        hints.push((sibling, hint));
                    }
                }
            }
            level = parent;
        }
        for (id, hint) in hints {
            if let Some(anchor) = self.doc.get_node_mut(id) {
                anchor.set_restyle_hint(hint);
            }
        }
    }
}
