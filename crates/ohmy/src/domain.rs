//! Pure domain types: display list IR, geometry, colors, ids, and animation timing.
//!
//! Nothing here imports GPUI, a CSS engine, or any I/O, and nothing reads a clock.
//!
//! `forbid(unsafe_code)` is applied to this module tree only. A crate-level `forbid` would
//! also bind the adapters, which may need `unsafe` later (platform surfaces, FFI). The T26
//! audit checks the domain and application trees for `unsafe` by grep.
//!
//! Layout:
//!
//! - [`ids`], [`geometry`], [`transform`], [`color`], [`oklab`], [`gamut`]: value objects
//! - [`fill`], [`border`], [`shadow`], [`text`], [`image`], [`path`], [`clip`], [`stacking`]:
//!   the parts of a display item
//! - [`item`], [`display_list`], [`spatial`]: the item enum, the validated list, and the
//!   spatial tree and clip table its items are placed in
//! - [`viewport`], [`element_state`], [`layout_snapshot`]: what the caller tells the engine
//!   and what comes back
//! - [`resources`]: font and image bytes keyed by [`ids::ResourceId`]
//! - [`classifier`]: native or raster decision for each item

#![forbid(unsafe_code)]

pub mod animation;
pub mod binding;
pub mod border;
pub mod build_report;
pub mod classifier;
pub mod clip;
pub mod color;
pub mod dashes;
pub mod display_list;
pub mod element_state;
pub mod fill;
pub mod focus;
pub mod font;
pub mod frame_cost;
pub mod gamut;
pub mod geometry;
pub mod hash;
pub mod ids;
pub mod image;
pub mod intersection;
pub mod item;
pub mod layout_snapshot;
pub mod oklab;
pub mod path;
pub mod region;
pub mod resources;
pub mod scroll;
pub mod scrollbar;
pub mod shadow;
pub mod slot;
pub mod snap;
pub mod spatial;
pub mod split;
pub mod stacking;
pub mod template;
pub mod text;
pub mod theme;
pub mod timeline;
pub mod transform;
pub mod transform_list;
pub mod utf16;
pub mod validity;
pub mod viewport;
pub mod window;
