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
    /// `Focus` sets `data-ohmy-focus-within` on the element and every ancestor (and clears it
    /// from those that no longer contain a focused element), and `FocusVisible` sets
    /// `data-ohmy-focus-visible` on the element. A document that reads CSS raw gets no mirror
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
        match state {
            ElementState::Focus => self.mirror_focus(node, on),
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
