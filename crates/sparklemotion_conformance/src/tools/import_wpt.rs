//! Copies the curated web-platform-tests subset into `fixtures/wpt/`.
//!
//! ```text
//! cargo run -p sparklemotion_conformance --bin import_wpt -- <wpt checkout> [tests per area]
//! ```
//!
//! A sparse, shallow checkout is enough: the directories in
//! `sparklemotion_conformance::import::AREAS`, plus `css/support`, `css/reference`, `images` and
//! `fonts`. Run it by hand, then run the conformance test with `SPARKLEMOTION_BLESS=1` and read the diff.

use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context as _, Result, bail};
use sparklemotion_conformance::{fixtures_dir, import};

/// Tests kept per area when the command line does not say.
const PER_AREA: usize = 25;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let Some(checkout) = args.next().map(PathBuf::from) else {
        bail!("usage: import_wpt <wpt checkout> [tests per area]");
    };
    let per_area = match args.next() {
        Some(n) => n.parse().context("tests per area must be a number")?,
        None => PER_AREA,
    };
    let commit = Command::new("git")
        .arg("-C")
        .arg(&checkout)
        .args(["rev-parse", "HEAD"])
        .output()
        .context("running git rev-parse")?;
    let commit = String::from_utf8_lossy(&commit.stdout).trim().to_owned();
    let source = format!("web-platform-tests/wpt@{commit}, {per_area} tests per area");
    let selection = import::select(&checkout, per_area)?;
    import::write(&checkout, &selection, &fixtures_dir().join("wpt"), &source)?;
    for (area, tests) in &selection.tests {
        println!("{area}: {} tests", tests.len());
    }
    println!("{} files copied from {source}", selection.file_count());
    Ok(())
}
