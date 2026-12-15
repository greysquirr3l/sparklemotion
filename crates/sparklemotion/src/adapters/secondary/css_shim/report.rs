//! What the shim reports besides the rewritten text: the rules it took out of the stylesheet
//! for Sparklemotion to implement, and the problems it met. Every location points into the text the
//! caller handed in, never into the rewritten text.

/// A place in the original stylesheet text. Lines and columns count from 1; a column counts
/// characters, not bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceLocation {
    /// The line, from 1.
    pub line: usize,
    /// The character in the line, from 1.
    pub column: usize,
    /// The byte offset in the original text.
    pub offset: usize,
}

impl SourceLocation {
    /// The location of byte `offset` in `text`. An offset past the end or inside a character
    /// is moved back to the nearest character boundary.
    #[must_use]
    pub fn of(text: &str, offset: usize) -> Self {
        let mut at = offset.min(text.len());
        while at > 0 && !text.is_char_boundary(at) {
            at -= 1;
        }
        let before = text.get(..at).unwrap_or_default();
        let line_start = before.rfind('\n').map_or(0, |i| i.saturating_add(1));
        let line = before
            .bytes()
            .filter(|b| *b == b'\n')
            .count()
            .saturating_add(1);
        let column = before
            .get(line_start..)
            .unwrap_or_default()
            .chars()
            .count()
            .saturating_add(1);
        Self {
            line,
            column,
            offset: at,
        }
    }
}

/// Which kind of rule was taken out.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExtractedKind {
    /// `@starting-style`, which the engine parses but never applies.
    StartingStyle,
    /// `@container` with its condition as written (`card (min-width: 400px)`).
    Container {
        /// The prelude after `@container`, trimmed.
        condition: String,
    },
}

/// One declaration of an extracted rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedDeclaration {
    /// The property name, lowercase unless it is a custom property.
    pub name: String,
    /// The value as written, trimmed, without `!important`.
    pub value: String,
    /// The declaration ended in `!important`.
    pub important: bool,
}

/// A style rule inside an extracted rule, or the declarations an extracted rule holds directly
/// when it sits inside a style rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedStyle {
    /// The selectors from the outermost enclosing style rule inwards, in the form the engine
    /// matches (pseudo-classes the shim rewrites are already attribute selectors). Empty for
    /// declarations directly inside a top-level `@starting-style`, which apply to nothing.
    pub selectors: Vec<String>,
    /// The declarations, in source order.
    pub declarations: Vec<ExtractedDeclaration>,
    /// Where the rule starts in the original text.
    pub location: SourceLocation,
}

/// A rule the shim removed from the stylesheet so that Sparklemotion can implement it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedRule {
    /// What the rule was.
    pub kind: ExtractedKind,
    /// The `@media`, `@supports` and `@layer` headers around it, outermost first, as the shim
    /// rewrote them.
    pub conditions: Vec<String>,
    /// The style rules and declarations it held.
    pub styles: Vec<ExtractedStyle>,
    /// Where its at-keyword starts in the original text.
    pub location: SourceLocation,
}

/// How serious a diagnostic is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Severity {
    /// The shim left part of the stylesheet as written; the engine may still use it.
    Warning,
}

/// What a diagnostic is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DiagnosticKind {
    /// A rule holds a token CSS cannot recover from (an unterminated string or `url(`, a
    /// stray closing bracket), so it is passed through without rewriting.
    UnparseableRule,
    /// The document reached its rewrite limit; everything after this point is passed through.
    RewriteLimit,
    /// The stylesheet nests deeper than the shim walks; the inner blocks are passed through.
    NestingLimit,
    /// The stylesheet has more rules than the limit allows; the rest are passed through.
    RuleLimit,
}

/// A problem the shim met, at its place in the original text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Diagnostic {
    /// How serious it is.
    pub severity: Severity,
    /// What it is about.
    pub kind: DiagnosticKind,
    /// Where it is.
    pub location: SourceLocation,
}

/// A `@keyframes` rule, reported for the animations Sparklemotion runs itself.
///
/// Those are the scroll-driven ones, whose progress the engine cannot compute. Unlike an
/// [`ExtractedRule`] it stays in the stylesheet, where the engine runs time-driven animations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyframesRule {
    /// The animation name, unquoted.
    pub name: String,
    /// The `@media`, `@supports` and `@layer` headers around it, outermost first, as the shim
    /// rewrote them.
    pub conditions: Vec<String>,
    /// One entry per keyframe block, in source order: `selectors` holds its single keyframe
    /// selector list as written (`from`, `50%, 75%`).
    pub frames: Vec<ExtractedStyle>,
    /// Where its at-keyword starts in the original text.
    pub location: SourceLocation,
}

/// One thing a stylesheet can ask of Sparklemotion beyond what the engine runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShimFeature {
    /// A declaration asks for a scroll-driven animation (`animation-timeline: scroll()`) or
    /// sets up a timeline (`scroll-timeline-name`).
    ScrollDriven,
    /// A transition has `allow-discrete`, so `display` may change part way through one.
    AllowDiscrete,
    /// A transition names `opacity` or a transform property, which Sparklemotion can run without the
    /// engine.
    Bindable,
    /// A declaration sets `font-optical-sizing`, which the engine mirrors after each cascade
    /// because Blitz does not apply it.
    OpticalSizing,
    /// A declaration clips a background to text (`background-clip: text`), which the display
    /// list builder paints through the glyphs.
    BackgroundClipText,
    /// A declaration sets `scroll-snap-type`, `scroll-snap-align` or `scroll-snap-stop`, so
    /// the engine looks for the snap areas of the document when it builds.
    ScrollSnap,
}

impl ShimFeature {
    const fn bit(self) -> u8 {
        match self {
            Self::ScrollDriven => 1,
            Self::AllowDiscrete => 1 << 1,
            Self::Bindable => 1 << 2,
            Self::OpticalSizing => 1 << 3,
            Self::BackgroundClipText => 1 << 4,
            Self::ScrollSnap => 1 << 5,
        }
    }
}

/// What a stylesheet asks of Sparklemotion beyond what the engine runs, so the engine can skip the work
/// for documents that ask for none of it.
///
/// ```
/// # #[cfg(feature = "document")]
/// # {
/// use sparklemotion::adapters::secondary::css_shim::{ShimFeature, ShimFeatures};
///
/// let mut features = ShimFeatures::default();
/// features.insert(ShimFeature::Bindable);
/// assert!(features.contains(ShimFeature::Bindable));
/// assert!(!features.contains(ShimFeature::ScrollDriven));
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShimFeatures(u8);

impl ShimFeatures {
    /// True when the stylesheet asks for `feature`.
    #[must_use]
    pub const fn contains(self, feature: ShimFeature) -> bool {
        self.0 & feature.bit() != 0
    }

    /// Records that the stylesheet asks for `feature`.
    pub const fn insert(&mut self, feature: ShimFeature) {
        self.0 |= feature.bit();
    }

    /// Adds everything `other` asks for.
    pub const fn extend(&mut self, other: Self) {
        self.0 |= other.0;
    }
}
