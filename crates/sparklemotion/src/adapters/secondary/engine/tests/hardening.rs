//! Hostile-input tests. `cargo test -p sparklemotion --features document hardening` selects them all.
//!
//! The memory-use checks live in `tests/hardening_memory.rs`, which has its own counting
//! allocator and so its own test binary.

mod contain;
mod failures;
mod hostile;
mod layout_state;
mod lengths;
mod limits;
pub(in crate::adapters::secondary::engine) mod props;
mod rewrites;
mod rule_cost;
mod scan;
mod scripts;
mod selector_work;
mod srcdoc;
mod support;
mod svg;
mod traversal;
