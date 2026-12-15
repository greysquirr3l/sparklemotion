//! Dynamic element states the caller supplies to the cascade.

/// A state that `:hover`, `:active`, `:focus`, `:focus-visible`, `:checked` and `:disabled`
/// match against. The engine never infers these from pointer or keyboard input; the host does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ElementState {
    /// The pointer is over the element.
    Hover,
    /// The element is being pressed.
    Active,
    /// The element has keyboard focus.
    Focus,
    /// The element has focus and the browser would draw a focus ring.
    FocusVisible,
    /// A checkbox, radio, or option is checked.
    Checked,
    /// A form control is disabled.
    Disabled,
}

impl ElementState {
    /// Every state, in declaration order.
    pub const ALL: [Self; 6] = [
        Self::Hover,
        Self::Active,
        Self::Focus,
        Self::FocusVisible,
        Self::Checked,
        Self::Disabled,
    ];

    /// The pseudo-class this state feeds, for diagnostics.
    #[must_use]
    pub const fn pseudo_class(self) -> &'static str {
        match self {
            Self::Hover => ":hover",
            Self::Active => ":active",
            Self::Focus => ":focus",
            Self::FocusVisible => ":focus-visible",
            Self::Checked => ":checked",
            Self::Disabled => ":disabled",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_state_names_a_distinct_pseudo_class() {
        let mut names: Vec<_> = ElementState::ALL.iter().map(|s| s.pseudo_class()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), ElementState::ALL.len());
    }
}
