//! Hostile-input tests. `cargo test -p ohmy --features document hardening` selects them all.
//!
//! The memory-use checks live in `tests/hardening_memory.rs`, which has its own counting
//! allocator and so its own test binary.

mod contain;
mod failures;
mod hostile;
mod lengths;
mod limits;
mod props;
mod scan;
mod scripts;
mod support;
mod svg;
mod traversal;
