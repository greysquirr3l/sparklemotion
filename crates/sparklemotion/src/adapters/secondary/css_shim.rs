//! The CSS shim: a pre-processor between author CSS and the engine.
//!
//! Blitz and Stylo parse several features they never implement, and answer `@supports` true for
//! them; others are compiled out of Stylo's servo build and dropped by the parser. The shim
//! rewrites author CSS so that what the engine cannot do reaches it in a form it can, what Sparklemotion
//! must implement itself is taken out and reported, and every `@supports` and `@media` answer
//! is truthful:
//!
//! - pseudo-classes the engine never matches (`:focus-within`, `:focus-visible`,
//!   `:placeholder-shown`, `:user-valid`, `:user-invalid`, `:popover-open`, `:open`) become
//!   attribute selectors (`[data-sparklemotion-focus-within]`) that the engine matches once Sparklemotion mirrors
//!   the state into the attribute ([`mirror_attribute`]);
//! - declarations of properties the engine drops (`accent-color`, `field-sizing`,
//!   `scroll-padding`, the scroll-timeline family, anchor positioning, `text-wrap`) and
//!   declarations whose value calls `anchor()` or `anchor-size()` move to `--sparklemotion-<property>`,
//!   registered to inherit as the real property does ([`registration_css`]), so the owning task
//!   reads them from the computed style;
//! - `@starting-style` and `@container` rules are taken out and returned as
//!   [`ExtractedRule`]s;
//! - each `@supports` leaf that names a feature in the [`Capabilities`] table, and each `@media`
//!   leaf on `prefers-reduced-motion`, `prefers-color-scheme`, `hover` or `any-hover`, is
//!   replaced with an always-true or always-false leaf.
//!
//! CSS the shim has nothing to rewrite comes out byte for byte as it went in. Every change is a
//! byte-range edit of the original text, so nothing is reformatted or reordered and unknown
//! constructs pass through untouched. The shim reads untrusted CSS: it never panics, bounds its
//! recursion, and caps rewrites and rules; malformed CSS passes through, reported as a
//! [`Diagnostic`] at its place in the original text.
//!
//! Nothing here depends on the engine. `docs/css-shim.md` lists every rewrite with examples.
//!
//! ```
//! # #[cfg(feature = "document")]
//! # {
//! use sparklemotion::adapters::secondary::css_shim::{ShimEnvironment, ShimLimits, shim_stylesheet};
//!
//! let css = ".field:focus-within label { color: red } p { color: blue }";
//! let out = shim_stylesheet(css, ShimEnvironment::default(), &ShimLimits::default())
//!     .expect("within limits");
//! assert_eq!(
//!     out.css,
//!     ".field[data-sparklemotion-focus-within] label { color: red } p { color: blue }"
//! );
//! # }
//! ```

mod cache;
mod capabilities;
mod conditions;
mod edit;
mod extract;
mod properties;
mod quirks;
mod report;
mod selectors;
mod walk;

pub use cache::ShimCache;
pub use capabilities::{Capabilities, Capability};
pub use properties::{
    BACKGROUND_CLIP_PROPERTY, CLIP_TEXT_LAYERS, OPTICAL_ATTRIBUTE, PLACEHOLDER_COLOR_PROPERTY,
    PLACEHOLDER_PREFIX, optical_sizing_css, registration_css,
};
pub use report::{
    Diagnostic, DiagnosticKind, ExtractedDeclaration, ExtractedKind, ExtractedRule, ExtractedStyle,
    KeyframesRule, Severity, ShimFeature, ShimFeatures, SourceLocation,
};
pub use selectors::mirror_attribute;

use crate::domain::viewport::{ColorScheme, HoverCapability, MediaFeatures, MotionPreference};

use walk::Body;

/// The media features the shim answers itself. The viewport size is not among them: the
/// engine evaluates size queries, so a resize never re-runs the shim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ShimMedia {
    /// `prefers-color-scheme`.
    pub color_scheme: ColorScheme,
    /// `prefers-reduced-motion`.
    pub motion: MotionPreference,
    /// `hover` and `any-hover`.
    pub hover: HoverCapability,
}

impl From<MediaFeatures> for ShimMedia {
    fn from(media: MediaFeatures) -> Self {
        Self {
            color_scheme: media.color_scheme,
            motion: media.motion,
            hover: media.hover,
        }
    }
}

/// Everything besides the text that decides the shim's output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ShimEnvironment {
    /// The caller's media features.
    pub media: ShimMedia,
    /// What Sparklemotion implements.
    pub capabilities: Capabilities,
    /// Whether the document is in quirks mode, which changes how a value is read: a length
    /// without a unit and a colour without a hash are read as Chrome reads them in quirks
    /// mode (see [`quirks`](self::quirks)).
    pub quirks: bool,
}

/// Caps on the work one call does, taken from the engine's limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShimLimits {
    /// Largest text accepted, in bytes. Over it the call fails.
    pub max_input_bytes: usize,
    /// Most edits one call makes. Past it the rest of the text passes through, with a
    /// [`DiagnosticKind::RewriteLimit`] warning.
    pub max_rewrites: usize,
    /// Most style rules walked. Past it the rest passes through, with a
    /// [`DiagnosticKind::RuleLimit`] warning.
    pub max_rules: usize,
    /// Deepest `{}` nesting walked. Deeper blocks pass through, with a
    /// [`DiagnosticKind::NestingLimit`] warning.
    pub max_nesting_depth: usize,
}

impl Default for ShimLimits {
    /// The engine's default limits.
    fn default() -> Self {
        Self {
            max_input_bytes: 4 * 1024 * 1024,
            max_rewrites: 100_000,
            max_rules: 50_000,
            max_nesting_depth: 32,
        }
    }
}

/// A call the shim refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ShimError {
    /// The text is larger than [`ShimLimits::max_input_bytes`].
    #[error("CSS input of {observed} bytes is over the limit of {max}")]
    InputTooLarge {
        /// The size of the text.
        observed: usize,
        /// The limit.
        max: usize,
    },
}

/// What the shim made of one stylesheet or `style` attribute.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Shimmed {
    /// The text to hand to the engine.
    pub css: String,
    /// How many edits were made. Zero means `css` equals the input.
    pub rewrites: usize,
    /// A `@media` leaf was decided from the media features, so the output changes when they do
    /// and the shim must run again.
    pub media_dependent: bool,
    /// The rules taken out, in source order.
    pub extracted: Vec<ExtractedRule>,
    /// The `@keyframes` rules, in source order. They stay in `css`.
    pub keyframes: Vec<KeyframesRule>,
    /// What the stylesheet asks of Sparklemotion beyond what the engine runs.
    pub features: ShimFeatures,
    /// What the shim could not rewrite.
    pub diagnostics: Vec<Diagnostic>,
}

/// Shims a stylesheet: the text of a `<style>` element or of a loaded sheet.
///
/// # Errors
///
/// Returns [`ShimError::InputTooLarge`] for text over [`ShimLimits::max_input_bytes`].
pub fn shim_stylesheet(
    css: &str,
    env: ShimEnvironment,
    limits: &ShimLimits,
) -> Result<Shimmed, ShimError> {
    run(css, env, limits, Body::Rules)
}

/// Shims the declarations of a `style` attribute.
///
/// ```
/// # #[cfg(feature = "document")]
/// # {
/// use sparklemotion::adapters::secondary::css_shim::{ShimEnvironment, ShimLimits, shim_declarations};
///
/// let out = shim_declarations(
///     "accent-color: #415f91; color: red",
///     ShimEnvironment::default(),
///     &ShimLimits::default(),
/// )
/// .expect("within limits");
/// assert_eq!(out.css, "--sparklemotion-accent-color: #415f91; color: red");
/// # }
/// ```
///
/// # Errors
///
/// Returns [`ShimError::InputTooLarge`] for text over [`ShimLimits::max_input_bytes`].
pub fn shim_declarations(
    css: &str,
    env: ShimEnvironment,
    limits: &ShimLimits,
) -> Result<Shimmed, ShimError> {
    run(css, env, limits, Body::Declarations)
}

fn run(
    css: &str,
    env: ShimEnvironment,
    limits: &ShimLimits,
    body: Body,
) -> Result<Shimmed, ShimError> {
    if css.len() > limits.max_input_bytes {
        return Err(ShimError::InputTooLarge {
            observed: css.len(),
            max: limits.max_input_bytes,
        });
    }
    let walked = walk::run(css, env, limits, body);
    let out = if walked.edits.is_empty() {
        css.to_owned()
    } else {
        edit::apply(css, &walked.edits)
    };
    Ok(Shimmed {
        css: out,
        rewrites: walked.edits.len(),
        media_dependent: walked.media_dependent,
        extracted: walked.extracted,
        keyframes: walked.keyframes,
        features: walked.features,
        diagnostics: walked.diagnostics,
    })
}

/// Rewrites the condition of `@supports` or `CSS.supports(condition)` so the engine answers it
/// truthfully: leaves naming a feature in `capabilities` become always-true or always-false.
///
/// ```
/// # #[cfg(feature = "document")]
/// # {
/// use sparklemotion::adapters::secondary::css_shim::{Capabilities, shim_supports_condition};
///
/// let today = Capabilities::default();
/// assert_eq!(
///     shim_supports_condition("(position: sticky)", today),
///     "(not (display: block))"
/// );
/// assert_eq!(shim_supports_condition("(display: grid)", today), "(display: grid)");
/// # }
/// ```
#[must_use]
pub fn shim_supports_condition(condition: &str, capabilities: Capabilities) -> String {
    let rewritten = conditions::supports(condition, 0, capabilities);
    let mut edits = rewritten.edits;
    edits.sort_by_key(|e| (e.start, e.end));
    edit::apply(condition, &edits)
}

/// The custom property a declaration of `property` with `value` moves to, when the shim moves
/// it: `Some("--sparklemotion-accent-color")` for `accent-color`, `None` for `color`.
///
/// ```
/// # #[cfg(feature = "document")]
/// # {
/// use sparklemotion::adapters::secondary::css_shim::moved_property;
///
/// assert_eq!(moved_property("accent-color", "red").as_deref(), Some("--sparklemotion-accent-color"));
/// assert_eq!(moved_property("top", "anchor(bottom)").as_deref(), Some("--sparklemotion-top"));
/// assert_eq!(moved_property("top", "10px"), None);
/// # }
/// ```
#[must_use]
pub fn moved_property(property: &str, value: &str) -> Option<String> {
    let lower = property.to_ascii_lowercase();
    if lower.starts_with("--") {
        return None;
    }
    if lower == "font-variation-settings" {
        return Some(properties::VARIATIONS_PROPERTY.to_owned());
    }
    (properties::dropped_property(&lower).is_some()
        || properties::ignored_property(&lower)
        || properties::value_uses_anchor(value))
    .then(|| format!("{}{lower}", properties::MOVED_PREFIX))
}

/// The inline declarations that setting `property: value` on an element's `style` becomes.
///
/// They land where the same declaration in a stylesheet would: a moved property under its
/// `--sparklemotion-*` name, `font-variation-settings` under its custom property, and the `font`
/// shorthand followed by its reset of the author's axes. Any other property is unchanged.
///
/// ```
/// # #[cfg(feature = "document")]
/// # {
/// use sparklemotion::adapters::secondary::css_shim::inline_declarations;
///
/// assert_eq!(
///     inline_declarations("accent-color", "red"),
///     vec![("--sparklemotion-accent-color".to_owned(), "red".to_owned())]
/// );
/// assert_eq!(
///     inline_declarations("font-variation-settings", "normal"),
///     vec![("--sparklemotion-font-variation-settings".to_owned(), "initial".to_owned())]
/// );
/// assert_eq!(inline_declarations("color", "red"), vec![("color".to_owned(), "red".to_owned())]);
/// # }
/// ```
#[must_use]
pub fn inline_declarations(property: &str, value: &str) -> Vec<(String, String)> {
    properties::inline_declarations(property, value)
}

/// The inline properties to remove when `property` is removed from an element's `style`: the
/// property and every name [`inline_declarations`] may have written for it.
///
/// ```
/// # #[cfg(feature = "document")]
/// # {
/// use sparklemotion::adapters::secondary::css_shim::inline_names;
///
/// assert!(inline_names("accent-color").contains(&"--sparklemotion-accent-color".to_owned()));
/// assert!(inline_names("font").contains(&"font-variation-settings".to_owned()));
/// # }
/// ```
#[must_use]
pub fn inline_names(property: &str) -> Vec<String> {
    properties::inline_names(property)
}

/// The CSS properties the shim keeps though the engine drops or ignores them: valid CSS that a
/// document may use.
///
/// ```
/// use sparklemotion::adapters::secondary::css_shim::handled_properties;
///
/// assert!(handled_properties().any(|p| p == "accent-color"));
/// ```
pub fn handled_properties() -> impl Iterator<Item = &'static str> {
    properties::handled()
}

#[cfg(test)]
mod tests;
