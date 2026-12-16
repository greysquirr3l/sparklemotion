//! The rendering mode a document is in.
//!
//! A document with no doctype, or with a doctype from before HTML 4, is a quirks-mode
//! document: browsers lay it out by the rules of the quirks standard
//! (<https://quirks.spec.whatwg.org/>) rather than by the CSS rules alone. The HTML parser
//! knows the mode from the doctype; this is where the mode is carried from the parser to the
//! layout, which is where the rules are applied (see `layout::quirks`).

use style::context::QuirksMode as SelectorQuirksMode;

/// The rendering mode a document is in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QuirksMode {
    /// The document is laid out by the CSS rules alone.
    #[default]
    NoQuirks,
    /// The document is laid out by the CSS rules, except for the quirks that a quirks-mode
    /// document has too.
    LimitedQuirks,
    /// The document is laid out by the quirks-mode rules.
    Quirks,
}

impl QuirksMode {
    /// The mode the selectors are matched in. A limited-quirks document matches class and id
    /// selectors case-insensitively, like a quirks-mode document.
    pub(crate) fn selector_mode(self) -> SelectorQuirksMode {
        match self {
            Self::NoQuirks => SelectorQuirksMode::NoQuirks,
            Self::LimitedQuirks | Self::Quirks => SelectorQuirksMode::Quirks,
        }
    }
}
