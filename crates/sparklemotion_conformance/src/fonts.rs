//! The fonts the fixtures need, which never enter git.
//!
//! Repository policy keeps font files out of git (`.gitignore`: `fonts/`, `*.ttf`, `*.otf`).
//! `import_wpt` records the WPT font files the imported tests use in `wpt/FONT-FILES`, and
//! `fetch_wpt_fonts` downloads exactly those from WPT at the commit `wpt/MANIFEST` names. A run
//! without them fails and names that command, instead of passing with fallback fonts.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

/// The command that restores the fonts, for messages.
pub const FETCH_COMMAND: &str = "cargo run -p sparklemotion_conformance --bin fetch_wpt_fonts";

/// True for a file the repository keeps out of git as a font: anything in WPT's `fonts/`
/// directory (its `ahem.css` included, which the directory rule also hides) and any TrueType
/// or OpenType file.
///
/// ```
/// use std::path::Path;
/// use sparklemotion_conformance::fonts::kept_out_of_git;
///
/// assert!(kept_out_of_git(Path::new("fonts/ahem.css")));
/// assert!(kept_out_of_git(Path::new("css/support/x.otf")));
/// assert!(!kept_out_of_git(Path::new("css/support/x.css")));
/// ```
#[must_use]
pub fn kept_out_of_git(relative: &Path) -> bool {
    relative.starts_with("fonts")
        || relative
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ttf") || e.eq_ignore_ascii_case("otf"))
}

/// The font files listed in `wpt/FONT-FILES`, relative to the `wpt/` directory.
///
/// # Errors
///
/// Returns an error when the list exists but cannot be read.
pub fn listed(root: &Path) -> Result<Vec<PathBuf>> {
    let path = root.join("wpt/FONT-FILES");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    Ok(text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(PathBuf::from)
        .collect())
}

/// The WPT commit `wpt/MANIFEST` records.
///
/// # Errors
///
/// Returns an error when the manifest is missing or names no commit.
pub fn commit(root: &Path) -> Result<String> {
    let path = root.join("wpt/MANIFEST");
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    text.lines()
        .find_map(|line| line.split_once("wpt@").map(|(_, rest)| rest))
        .and_then(|rest| rest.split(|c: char| !c.is_ascii_hexdigit()).next())
        .filter(|hash| hash.len() == 40)
        .map(str::to_owned)
        .context("wpt/MANIFEST names no commit")
}

/// Fails, naming [`FETCH_COMMAND`], when a listed font is missing.
///
/// # Errors
///
/// Returns an error listing the missing files.
pub fn require(root: &Path) -> Result<()> {
    let missing: Vec<String> = listed(root)?
        .into_iter()
        .filter(|font| !root.join("wpt").join(font).is_file())
        .map(|font| font.display().to_string())
        .collect();
    if !missing.is_empty() {
        bail!(
            "fonts are kept out of git and {} are missing ({}); run `{FETCH_COMMAND}`",
            missing.len(),
            missing.join(", ")
        );
    }
    Ok(())
}
