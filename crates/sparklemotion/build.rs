//! Builds the revision stamp the crate reports.
//!
//! The stamp exists because a stale binary can answer for the current source.
//! Cargo skips an example whose required features are off and leaves the
//! previous binary in place, so a program built earlier keeps running and
//! looks like the one the current tree would build. A program that prints
//! this stamp says which build it is.
//!
//! The stamp is the short hash of the commit, with "-dirty" when the tree had
//! uncommitted changes, or "unknown" when the build did not come from a git
//! checkout, which is the case for a crate published to crates.io.

use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    // The HEAD file changes when a commit lands, so the stamp follows the
    // checkout instead of freezing at the first build.
    let head = Path::new("../../.git/HEAD");
    if head.exists() {
        println!("cargo:rerun-if-changed={}", head.display());
    }

    println!("cargo:rustc-env=SPARKLEMOTION_BUILD={}", revision());
}

fn revision() -> String {
    let Some(head) = git(&["rev-parse", "--short", "HEAD"]) else {
        return String::from("unknown");
    };
    if head.is_empty() {
        return String::from("unknown");
    }
    let dirty = git(&["status", "--porcelain"]).is_some_and(|status| !status.is_empty());
    if dirty { format!("{head}-dirty") } else { head }
}

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}
