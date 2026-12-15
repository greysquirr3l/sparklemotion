//! The capability table: which CSS features Sparklemotion and the engine really implement.
//!
//! The shim answers every `@supports` condition that names one of these features from this
//! table instead of from the engine, because the engine says true for anything it can parse.
//! Each capability names the task that owns the behaviour; that task flips the default when the
//! behaviour lands and adds a test that the `@supports` answer is now true.

/// A feature whose `@supports` answer the shim decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Capability {
    /// `:focus-within`, matched through the `data-sparklemotion-focus-within` mirror attribute.
    FocusWithin,
    /// `:focus-visible`, matched through the `data-sparklemotion-focus-visible` mirror attribute.
    FocusVisible,
    /// `:placeholder-shown`.
    PlaceholderShown,
    /// `:user-valid` and `:user-invalid`.
    UserValidity,
    /// `:popover-open` and the `popover` attribute.
    PopoverOpen,
    /// `:open` on `<details>`, `<dialog>` and pickers.
    Open,
    /// `anchor-name`, `position-anchor`, `anchor()` and `anchor-size()`.
    AnchorPositioning,
    /// Scroll-driven animations: `scroll-timeline-*`, `view-timeline-*`, `timeline-scope`,
    /// `animation-range`, and `animation-timeline: scroll()` or `view()`.
    ScrollDrivenAnimations,
    /// `@starting-style`.
    StartingStyle,
    /// `position: sticky`.
    PositionSticky,
    /// CSS counters: `counter-increment`, `counter-reset`, `counter-set`, `counter()`.
    Counters,
    /// `@container` and `container-type`.
    ContainerQueries,
    /// `accent-color`.
    AccentColor,
    /// `field-sizing`.
    FieldSizing,
    /// `scroll-padding` and its longhands.
    ScrollPadding,
    /// `scroll-snap-type`, `scroll-snap-align` and `scroll-snap-stop`.
    ScrollSnap,
    /// `text-wrap`.
    TextWrap,
    /// `:valid`, `:invalid`, `:required` and `:optional`, from constraint validation.
    ConstraintValidation,
    /// `app-region: drag` and `no-drag` (and `-webkit-app-region`), for custom titlebars.
    AppRegion,
}

impl Capability {
    /// Every capability, in declaration order.
    pub const ALL: [Self; 19] = [
        Self::FocusWithin,
        Self::FocusVisible,
        Self::PlaceholderShown,
        Self::UserValidity,
        Self::PopoverOpen,
        Self::Open,
        Self::AnchorPositioning,
        Self::ScrollDrivenAnimations,
        Self::StartingStyle,
        Self::PositionSticky,
        Self::Counters,
        Self::ContainerQueries,
        Self::AccentColor,
        Self::FieldSizing,
        Self::ScrollPadding,
        Self::ScrollSnap,
        Self::TextWrap,
        Self::ConstraintValidation,
        Self::AppRegion,
    ];

    /// The task that implements the behaviour and flips this capability.
    #[must_use]
    pub const fn owner(self) -> &'static str {
        match self {
            Self::FocusWithin | Self::FocusVisible => "T17 (css-shim)",
            Self::PlaceholderShown
            | Self::UserValidity
            | Self::AccentColor
            | Self::FieldSizing
            | Self::ConstraintValidation => "T13 (document-forms)",
            Self::PopoverOpen | Self::Open | Self::AnchorPositioning | Self::AppRegion => {
                "T19 (window-integration)"
            }
            Self::ScrollDrivenAnimations | Self::StartingStyle => "T14 (css-animations)",
            Self::PositionSticky | Self::ScrollPadding => "T12 (document-input)",
            Self::ScrollSnap => "T31 (scroll-snap)",
            Self::Counters | Self::TextWrap => "T08 (display-list builder), known gap",
            Self::ContainerQueries => "an optional container-query polyfill, known gap",
        }
    }

    const fn bit(self) -> u32 {
        1 << (self as u32)
    }
}

/// Which capabilities are implemented. The default is what Sparklemotion implements today.
///
/// ```
/// # #[cfg(feature = "document")]
/// # {
/// use sparklemotion::adapters::secondary::css_shim::{Capabilities, Capability};
///
/// let today = Capabilities::default();
/// assert!(today.supports(Capability::FocusWithin));
/// assert!(!today.supports(Capability::PositionSticky));
///
/// let later = today.with(Capability::PositionSticky, true);
/// assert!(later.supports(Capability::PositionSticky));
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Capabilities {
    bits: u32,
}

impl Default for Capabilities {
    fn default() -> Self {
        Self::none()
            .with(Capability::FocusWithin, true)
            .with(Capability::FocusVisible, true)
            .with(Capability::PlaceholderShown, true)
            .with(Capability::UserValidity, true)
            .with(Capability::ConstraintValidation, true)
            .with(Capability::AccentColor, true)
            .with(Capability::FieldSizing, true)
            .with(Capability::ScrollDrivenAnimations, true)
            .with(Capability::StartingStyle, true)
            .with(Capability::ScrollSnap, true)
    }
}

impl Capabilities {
    /// No capability at all.
    #[must_use]
    pub const fn none() -> Self {
        Self { bits: 0 }
    }

    /// Whether `capability` is implemented.
    #[must_use]
    pub const fn supports(self, capability: Capability) -> bool {
        self.bits & capability.bit() != 0
    }

    /// The same table with `capability` turned on or off.
    #[must_use]
    pub const fn with(self, capability: Capability, on: bool) -> Self {
        let bits = if on {
            self.bits | capability.bit()
        } else {
            self.bits & !capability.bit()
        };
        Self { bits }
    }
}
