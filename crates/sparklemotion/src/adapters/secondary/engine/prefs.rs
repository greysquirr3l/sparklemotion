//! Stylo preferences the engine turns on, once per process.
//!
//! Stylo gates some standard features behind process-wide preferences that default to off.
//! `:has()` is one: with the preference off the parser drops every rule that uses it, and
//! `@supports selector(:has(*))` is false. The preferences are global atomics, so they are set
//! before the first document is created and never changed afterwards.

use std::sync::Once;

static APPLIED: Once = Once::new();

/// Turns the preferences on. Idempotent, and cheap after the first call.
pub(super) fn apply() {
    APPLIED.call_once(|| {
        stylo_static_prefs::set_pref!("layout.css.has-selector.enabled", true);
        // `font-variation-settings` and `font-optical-sizing`: with it off Stylo drops both, so
        // no page could set a variable-font axis.
        stylo_static_prefs::set_pref!("layout.variable_fonts.enabled", true);
    });
}
