//! Restores the WPT font files the fixtures use, which never enter git.
//!
//! ```text
//! cargo run -p sparklemotion_conformance --bin fetch_wpt_fonts
//! ```
//!
//! It downloads each file `fixtures/wpt/FONT-FILES` lists that is not already there, from
//! web-platform-tests at the commit `fixtures/wpt/MANIFEST` records, with `curl` (no HTTP crate
//! enters the graph for a tool that runs once per clone). WPT's licence covers the files; it is
//! tracked as `fixtures/wpt/LICENSE.md`.
//!
//! Every file is checked against `fixtures/wpt/FONT-CHECKSUMS`, whether it was just downloaded
//! or was already in place. The checksums are of the bytes as they sit in the tree, which is not
//! the same as the bytes upstream: `ahem.css` is rewritten after it is downloaded, so the
//! upstream digest would never match.
//!
//! `--write` rewrites the checksum file from what is in the tree. It is how the file is
//! refreshed when the pinned WPT commit moves, and the only way to change it.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use anyhow::{Context as _, Result, bail};
use sparklemotion_conformance::fixtures_dir;
use sparklemotion_conformance::fonts::{CHECKSUMS_FILE, FETCH_COMMAND, checksums, commit, listed};
use sparklemotion_conformance::import::localise;
use sparklemotion_conformance::mirror::sha256_file;

fn main() -> Result<()> {
    let root = fixtures_dir();
    let commit = commit(&root)?;
    let write = std::env::args().any(|arg| arg == "--write");
    let expected = checksums(&root)?;

    let mut fetched = 0_usize;
    for font in listed(&root)? {
        let destination = root.join("wpt").join(&font);
        if destination.is_file() {
            continue;
        }
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let path = font.to_string_lossy().replace('\\', "/");
        let url =
            format!("https://raw.githubusercontent.com/web-platform-tests/wpt/{commit}/{path}");
        let status = Command::new("curl")
            .args([
                "--fail",
                "--silent",
                "--show-error",
                "--location",
                "--output",
            ])
            .arg(&destination)
            .arg(&url)
            .status()
            .context("running curl")?;
        if !status.success() {
            bail!("could not download {url}");
        }
        // `ahem.css` names `/fonts/Ahem.ttf`; rewrite it as the import did.
        if font
            .extension()
            .is_some_and(|e| matches!(e.to_str(), Some("css" | "html" | "htm" | "xht")))
        {
            let text = std::fs::read_to_string(&destination)?;
            std::fs::write(&destination, localise(&font, &text)?)?;
        }
        println!("{path}");
        fetched += 1;
    }

    // The digests of the files as they are in the tree, which is what the
    // manifest records.
    let mut actual = BTreeMap::new();
    for font in listed(&root)? {
        let path = font.to_string_lossy().replace('\\', "/");
        let digest = sha256_file(&root.join("wpt").join(&font))?;
        actual.insert(path, digest);
    }

    if write {
        // Say what changed, so the diff in the commit is the review.
        for (path, digest) in &actual {
            match expected.get(path) {
                Some(previous) if previous == digest => {}
                Some(previous) => println!("{path}: {previous} -> {digest}"),
                None => println!("{path}: (new) {digest}"),
            }
        }
        write_manifest(&root, &actual)?;
        println!("{CHECKSUMS_FILE} written from the files in the tree");
    } else {
        for (path, digest) in &actual {
            match expected.get(path) {
                Some(want) if want == digest => {}
                Some(want) => bail!(
                    "{path} does not match the checksum in {CHECKSUMS_FILE}: expected {want}, got {digest}"
                ),
                None => bail!(
                    "{path} has no checksum in {CHECKSUMS_FILE}; run `{FETCH_COMMAND} --write`"
                ),
            }
        }
        println!(
            "{} font files verified against {CHECKSUMS_FILE}",
            actual.len()
        );
    }

    println!("{fetched} font files fetched from web-platform-tests/wpt@{commit}");
    Ok(())
}

/// Writes the checksums, in the format `sha256sum` reads.
///
/// # Errors
///
/// Returns an error when the file cannot be written.
fn write_manifest(root: &Path, checksums: &BTreeMap<String, String>) -> Result<()> {
    let path = root.join("wpt").join(CHECKSUMS_FILE);
    let mut text = String::new();
    text.push_str("# The SHA-256 of each WPT font file, as it sits in the tree.\n");
    text.push_str("#\n");
    text.push_str(
        "# The digests are of the bytes in the tree, not of the bytes upstream: ahem.css\n",
    );
    text.push_str("# is rewritten after it is downloaded, so the upstream digest never matches.\n");
    text.push_str("#\n");
    text.push_str(
        "# Written by `cargo run -p sparklemotion_conformance --bin fetch_wpt_fonts --write`.\n",
    );
    for (file, digest) in checksums {
        let _ = writeln!(text, "{digest}  {file}");
    }
    std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}
