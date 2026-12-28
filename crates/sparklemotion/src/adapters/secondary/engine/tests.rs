//! Engine adapter tests. Everything here runs against the real blitz-dom.
#![expect(
    clippy::literal_string_with_formatting_args,
    reason = "inline CSS such as `a{height:1px}` looks like a format argument"
)]

mod cascade;
mod css_properties;
mod decorations;
mod form_fields;
pub(in crate::adapters::secondary::engine) mod hardening;
mod horizontal_scroll;
mod incremental;
mod interaction;
mod layout;
mod matrix;
mod mutation_limits;
mod ports;
#[cfg(feature = "quirks-mode")]
mod quirks;
mod resources;
mod scroll_snap;
mod shim;
mod starting_style;
mod support;
mod svg;
mod timelines;
mod top_layer;
mod transforms;
mod typed_animation;
