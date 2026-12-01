//! Use cases: load a document, apply a mutation, build a frame, dispatch input,
//! tick animations.
//!
//! Each handler declares the port trait it calls next to itself. Nothing here
//! imports GPUI, a CSS engine, or any I/O.
