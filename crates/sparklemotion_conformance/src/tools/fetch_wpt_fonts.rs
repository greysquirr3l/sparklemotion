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

use std::process::Command;

use anyhow::{Context as _, Result, bail};
use sparklemotion_conformance::fixtures_dir;
use sparklemotion_conformance::fonts::{commit, listed};
use sparklemotion_conformance::import::localise;

fn main() -> Result<()> {
    let root = fixtures_dir();
    let commit = commit(&root)?;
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
    println!("{fetched} font files fetched from web-platform-tests/wpt@{commit}");
    Ok(())
}
