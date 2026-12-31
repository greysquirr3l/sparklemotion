//! The CSS engine adapter: HTML parsing, cascade, and layout through blitz-dom.
//!
//! This is the only place in the crate that imports a blitz-family crate, and nothing here
//! exposes a Blitz type. Stylo, Taffy, and Parley sit behind it.
//!
//! The quirks-mode rules are behind the `quirks-mode` feature. They need a Blitz that
//! carries the patch described in `third_party/README.md`, and crates.io does not carry that
//! patch, so a build against crates.io lays every document out by the CSS rules alone.
//!
//! Parse, don't validate: the base URL, selectors, names, and declarations that come from
//! outside are checked once, at this boundary, and rejected with an [`EngineError`] that
//! names what was wrong. Node ids are the domain [`NodeId`](crate::domain::ids::NodeId);
//! an id whose node was removed yields [`EngineError::NodeNotFound`].
//!
//! Files:
//!
//! - [`document`]: [`EngineDocument`], parse, stylesheets, viewport and media, resolve
//! - [`mutation`]: the script-free interaction API (attributes, classes, `data-*`, inline
//!   style, text, append and remove, style flush)
//! - [`query`]: selectors, node at point, layout boxes, computed style, `@supports`
//! - `computed`: the values a computed style holds, the names the CSS shim moves a
//!   property to, and the lengths those names carry
//! - [`states`]: element states and custom properties supplied by the caller
//! - [`loader`]: [`ResourceLoader`] and the file, embedded, and chained loaders
//! - [`limits`]: [`Limits`] and [`LimitKind`], the untrusted-content limits and their defaults
//! - `html_scan`, `css_scan`, `dom_check`: the checks that enforce them before and after the
//!   parse (see `docs/security.md`)
//! - `css_tokens`, `css_lengths`, `html_lengths`, `attr_text`, `edit`: the rewrites that clamp a
//!   number too large for float layout and cut an `@import` Blitz would panic on, each on the
//!   span of one real token and nothing else; `selector_work`, `rule_cost` and
//!   `rule_reader` estimate cascade cost
//! - `provider`, `admission`, `sniff`, `data_url`: how a document's fetches are answered,
//!   budgeted and checked
//! - [`ports`]: implementations of the application handlers' port traits
//! - `fonts`: the font context documents are built with, so a font family whose faces tie
//!   across files resolves to the same face every run
//! - `shim`: runs every author stylesheet and `style` attribute through the
//!   [`css_shim`](crate::adapters::secondary::css_shim), re-runs it when the media features it
//!   reads change, and mirrors focus states into the attributes its selectors match
//! - `validity`, `form_state`: constraint validation, and the form-control mirrors (`:valid`,
//!   `:placeholder-shown`, `:user-invalid` and the rest) and `field-sizing: content` heights
//!   that [`EngineDocument::resolve`] brings up to date

mod admission;
mod anchors;
mod attr_text;
mod bindings;
pub mod computed;
mod css_lengths;
mod css_scan;
mod css_tokens;
mod data_url;
mod datalist;
mod diagnostics;
mod discrete;
mod display_list;
mod document;
mod dom_check;
mod edit;
mod error;
mod fonts;
mod form_state;
mod guard;
mod html_lengths;
mod html_scan;
mod insert;
mod keyframe_bindings;
mod limits;
mod loader;
mod mutation;
mod names;
mod optical;
mod password;
mod ports;
mod prefs;
mod provider;
mod query;
#[cfg(feature = "quirks-mode")]
mod quirks;
mod rule_cost;
mod rule_reader;
mod scroll;
mod selection;
mod selector_work;
mod shim;
mod slots;
mod snapshot;
mod sniff;
mod starting_style;
mod states;
mod svg;
mod text_input;
mod timelines;
mod top_layer;
mod validity;
mod window;

pub use datalist::DatalistOption;
pub use document::{EngineDocument, EngineOptions, EngineParser};
pub use error::{EngineError, NameKind};
pub use fonts::register_font;
pub use guard::silence_contained_panics;
pub use limits::{LimitKind, Limits};
pub use loader::{ChainLoader, EmbeddedLoader, FileLoader, LoadError, ResourceLoader, ResourceUrl};
#[cfg(feature = "quirks-mode")]
pub use quirks::QuirksMode;
pub use text_input::{CaretMove, TextEdit, TextFieldState};
pub use top_layer::PopoverAction;

#[cfg(test)]
mod tests;
