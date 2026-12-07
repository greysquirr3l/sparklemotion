//! Driven adapters: the CSS engine, the CSS shim in front of it, the CPU rasterizer, and
//! resource loaders.
//!
//! Engine crates are imported only under the `engine` module.

#[cfg(feature = "document")]
pub mod css_shim;
#[cfg(feature = "document")]
pub mod engine;
#[cfg(feature = "raster-effects")]
pub mod raster;
#[cfg(test)]
pub(crate) mod test_font;
