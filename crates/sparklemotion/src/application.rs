//! Use cases: load a document, apply a mutation, build a frame, present frames without redoing
//! work, look up what is at a point, feed element states and theme values.
//!
//! Each handler declares the port trait it calls next to itself. Nothing here
//! imports GPUI, a CSS engine, or any I/O.

pub mod apply_mutation;
pub mod build_display_list;
pub mod build_frame;
pub mod hit_test;
pub mod load_document;
pub mod patch_template;
pub mod present_frame;
pub mod set_environment;
