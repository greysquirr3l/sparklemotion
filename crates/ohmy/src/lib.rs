//! Render desktop UI with GPUI, either from native elements written with an
//! HTML-like macro or from standards-based HTML and CSS documents.
//!
//! The crate follows a collapsed hexagonal layout:
//!
//! - [`domain`]: pure value types and functions
//! - [`application`]: use cases, each owning its narrow port traits
//! - [`adapters`]: primary (GPUI) and secondary (engine, raster, resources) sides

pub mod adapters;
pub mod application;
pub mod domain;

#[doc(hidden)]
pub use adapters::primary::html::__gpui;

pub use adapters::primary::html::html;
