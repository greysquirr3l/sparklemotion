//! Where a link may go: inside the allowlisted directory, and nowhere else.
//!
//! The document never follows a link itself. It emits a typed navigate event with the `href`
//! as it is written, and the example decides what to do with it. This is that decision: a link
//! to another page of the lab is opened, and every other link is refused.

use std::path::{Path, PathBuf};

/// What a link points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A page inside the allowlisted directory.
    Page(PathBuf),
    /// A link the example does not open: it is not a page of the lab.
    Refused(String),
}

/// Resolves `href` against the allowlisted directory `dir`.
///
/// Only a file inside `dir` is a page of the lab. A link to another host, a link that climbs
/// out of the directory, and a link to something that is not a file are all refused.
#[must_use]
pub fn resolve(dir: &Path, href: &str) -> Target {
    // A scheme, a protocol-relative URL, or a fragment on its own names no file.
    if href.starts_with('#') || href.contains("://") || href.starts_with("//") {
        return Target::Refused(href.to_owned());
    }
    // The query and the fragment are not part of the file name.
    let name = href.split(['?', '#']).next().unwrap_or(href);
    if name.is_empty() {
        return Target::Refused(href.to_owned());
    }
    let Ok(dir) = dir.canonicalize() else {
        return Target::Refused(href.to_owned());
    };
    let Ok(path) = dir.join(name).canonicalize() else {
        return Target::Refused(href.to_owned());
    };
    // The file has to be inside the directory, and it has to be a file.
    if !path.starts_with(&dir) || !path.is_file() {
        return Target::Refused(href.to_owned());
    }
    Target::Page(path)
}
