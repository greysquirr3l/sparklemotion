//! Reftest harness for `sparklemotion`. Not published.
//!
//! It renders fixtures offscreen with GPUI's headless renderer and compares the pixels: WPT
//! reftests against their own reference pages, Sparklemotion's pages against Chrome screenshots, and
//! serialised display lists against blessed images (see [`fixture`]). `tests/conformance.rs`
//! runs every fixture, writes `docs/conformance.md`, and fails when a fixture that used to pass
//! stops passing.
//!
//! Tools come with it, all run by hand: `chrome_refs` takes the Chrome screenshots, `import_wpt`
//! copies the curated WPT subset out of a WPT checkout, and `survey` compares any folder of pages
//! with Chrome and says why they differ (see [`survey`]). None runs in CI, which needs neither
//! Chrome nor WPT.

#![cfg_attr(
    test,
    expect(
        dead_code_pub_in_binary,
        reason = "the unit-test harness builds this crate as a binary; the API is used by \
                  tests/conformance.rs and the tools"
    )
)]

pub mod chrome;
pub mod compare;
pub mod fixture;
pub mod fonts;
pub mod import;
pub mod mirror;
pub mod paint;
pub mod recipe;
pub mod render;
pub mod report;
pub mod run;
pub mod survey;

use std::path::PathBuf;

/// The fixtures directory of this crate.
#[must_use]
pub fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}
