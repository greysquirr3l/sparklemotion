//! Paint backend tests that need a window.
//!
//! They run GPUI's `HeadlessAppContext` with the real CoreText text system and the headless
//! Metal renderer, so they check real pixels. Both exist on macOS only; the other platforms
//! compile the backend and run the unit tests next to each module.

#[cfg(target_os = "macos")]
mod harness;
#[cfg(target_os = "macos")]
mod pixels;
#[cfg(target_os = "macos")]
mod raster_cache;
#[cfg(all(target_os = "macos", feature = "document"))]
mod text;
