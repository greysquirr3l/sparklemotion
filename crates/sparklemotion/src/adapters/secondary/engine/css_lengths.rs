//! Clamping CSS numbers that are too large for float layout.
//!
//! A length whose value overflows `f32` makes Parley assert while it breaks a line, because
//! the advance it computes no longer fits the space it was given (`padding:1e38px` is enough).
//! Browsers do not overflow: they clamp a length to the largest magnitude their layout engine
//! can carry. This module does the same, so the value that reaches Blitz is one the engine can
//! lay out.
//!
//! What it rewrites is decided by the token walk in [`css_tokens`](super::css_tokens): the
//! digits of a genuine number, percentage or dimension token whose magnitude is over the
//! bound, and nothing else. The sign and the unit stay as written (`-99999999px` becomes
//! `-33554428px`), and every other byte of the source is untouched. Colours (`#9e9e9e`),
//! identifiers, `unicode-range`, strings, comments and `url()` bodies are not numbers.
//!
//! The walk cannot tell a length from an `opacity`, so a unitless number is clamped like any
//! other, which no real stylesheet notices. The exception is `z-index` and `order`: they take
//! integers, which Stylo reads as an `i32` and saturates, so an integer written there is left
//! as it is.

use super::css_tokens::walk;
use super::edit::Edit;
use super::limits::Exceeded;

/// The numbers in a stylesheet or `style` value that are too large, as edits that replace
/// them. The edits are sorted by position and do not overlap.
///
/// # Errors
///
/// Returns the crossing when the text nests blocks deeper than the walk allows.
pub(super) fn clamp_css_lengths(css: &str) -> Result<Vec<Edit>, Exceeded> {
    Ok(walk(css, false)?.numbers)
}

/// The text of a stylesheet or `style` value with every over-large number clamped.
///
/// # Errors
///
/// As [`clamp_css_lengths`].
pub(super) fn clamp_css_text(css: &str) -> Result<String, Exceeded> {
    let edits = clamp_css_lengths(css)?;
    if edits.is_empty() {
        return Ok(css.to_owned());
    }
    Ok(super::edit::apply(css, &edits))
}
