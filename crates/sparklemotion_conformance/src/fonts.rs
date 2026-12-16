//! The WPT font files the fixtures need, which never enter git.
//!
//! `import_wpt` records the font files the imported tests use in `wpt/FONT-FILES`, and
//! `fetch_wpt_fonts` downloads exactly those from WPT at the commit `wpt/MANIFEST` names. A run
//! without them fails and names that command, instead of passing with fallback fonts.
//!
//! The files are checked against `wpt/FONT-CHECKSUMS` once they are in place, so the bytes the
//! fixtures load are the bytes the repository records. That deserves a file of its own, because
//! the bytes in the tree are not the bytes upstream: `ahem.css` is rewritten after it is
//! downloaded, so the upstream digest would never match.
//!
//! The repository's own font is a different matter. The pattern lab's Inter is tracked, with its
//! SIL OFL licence beside it, because the repository ships the font it tests against.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

/// The command that restores the fonts, for messages.
pub const FETCH_COMMAND: &str = "cargo run -p sparklemotion_conformance --bin fetch_wpt_fonts";

/// The name of the file the checksums live in, beside the font list.
pub const CHECKSUMS_FILE: &str = "FONT-CHECKSUMS";

/// True for a file the repository keeps out of git as a font: anything in WPT's `fonts/`
/// directory (its `ahem.css` included, which the directory rule also hides) and any TrueType
/// or OpenType file.
///
/// This is about the WPT import: the fonts WPT ships are restored by [`FETCH_COMMAND`] rather
/// than imported into the tree. The repository's own font is tracked, and nothing here decides
/// that.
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

/// The SHA-256 of each font file, as `wpt/FONT-CHECKSUMS` records it.
///
/// The file is in the format `sha256sum` writes and reads: a hex digest, two spaces, and the
/// path relative to the `wpt/` directory. Lines that begin with `#` are comments, which
/// `sha256sum -c` skips.
///
/// # Errors
///
/// Returns an error when the file exists but cannot be read, and when a line is neither a
/// comment nor a `<digest>  <path>` pair.
pub fn checksums(root: &Path) -> Result<HashMap<String, String>> {
    let path = root.join("wpt").join(CHECKSUMS_FILE);
    if !path.exists() {
        return Ok(HashMap::new());
    }
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    parse_checksums(&text).with_context(|| format!("parsing {}", path.display()))
}

/// Parses the manifest text into a digest per file.
///
/// # Errors
///
/// Returns an error when a line is neither a comment nor a `<digest>  <path>` pair, and when
/// the digest is not a SHA-256.
fn parse_checksums(text: &str) -> Result<HashMap<String, String>> {
    let mut checksums = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (digest, file) = line
            .split_once("  ")
            .context("a line is not a '<sha256>  <path>' pair")?;
        let digest = digest.trim();
        if digest.len() != 64 || !digest.chars().all(|c| c.is_ascii_hexdigit()) {
            bail!("{digest} is not a SHA-256");
        }
        checksums.insert(file.trim().replace('\\', "/"), digest.to_owned());
    }
    Ok(checksums)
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

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "b719ecb31c5b21fc573c03f6421c74ac63c271a5a3ff841e34f9705fb94b8448";

    #[test]
    fn a_checksum_line_is_a_digest_and_a_path() {
        let parsed = parse_checksums(&format!("{DIGEST}  fonts/Ahem.ttf\n")).expect("parses");
        assert_eq!(parsed.get("fonts/Ahem.ttf"), Some(&DIGEST.to_owned()));
    }

    #[test]
    fn comments_and_blank_lines_are_skipped() {
        let text = format!("# a comment\n\n{DIGEST}  fonts/Ahem.ttf\n");
        let parsed = parse_checksums(&text).expect("parses");
        assert_eq!(parsed.len(), 1);
    }

    #[test]
    fn a_line_that_is_not_a_pair_is_an_error() {
        assert!(parse_checksums("not a checksum line\n").is_err());
    }

    #[test]
    fn a_digest_that_is_not_a_sha256_is_an_error() {
        assert!(parse_checksums("abcd  fonts/Ahem.ttf\n").is_err());
    }
}
