//! Driving adapters: the GPUI integration. This is the only place `gpui` is imported.

#[cfg(feature = "document")]
pub mod document;
pub mod html;
pub mod paint;
pub mod theme;
