//! The CSS engine adapter: HTML parsing, cascade, and layout through blitz-dom.
//!
//! This is the only place in the crate that imports a blitz-family crate, and nothing here
//! exposes a Blitz type. Stylo, Taffy, and Parley sit behind it.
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
//! - [`states`]: element states and custom properties supplied by the caller
//! - [`loader`]: [`ResourceLoader`] and the file, embedded, and chained loaders
//! - [`limits`]: the seam T07 fills with untrusted-content limits
//! - [`ports`]: implementations of the application handlers' port traits

mod document;
mod error;
mod limits;
mod loader;
mod mutation;
mod names;
mod ports;
mod prefs;
mod query;
mod states;

pub use document::{EngineDocument, EngineOptions, EngineParser};
pub use error::{EngineError, NameKind};
pub use limits::Limits;
pub use loader::{ChainLoader, EmbeddedLoader, FileLoader, LoadError, ResourceLoader, ResourceUrl};

#[cfg(test)]
mod tests;
