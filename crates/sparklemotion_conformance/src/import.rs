//! Copying a curated subset of web-platform-tests reftests into the fixtures directory.
//!
//! A test is taken only when everything it needs is static and on disk: no script, no
//! `reftest-wait`, no frames or plugins, no remote resources, and a reference that is not
//! itself a reftest (a chain). Its stylesheets, images and fonts come with it, and URLs that
//! start at the WPT root (`/fonts/Ahem.ttf`) are rewritten relative to the file, because the
//! harness serves files from one directory with no server in front. From the tests that
//! qualify, each area keeps an evenly spread sample in path order, so a re-import of the same
//! WPT commit picks the same tests.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use crate::fixture::start_tags;

/// The WPT directories the harness tracks.
pub const AREAS: [&str; 9] = [
    "css/css-backgrounds",
    "css/css-borders",
    "css/css-flexbox",
    "css/css-grid",
    "css/css-text",
    "css/css-transforms",
    "css/css-transitions",
    "css/filter-effects",
    "css/compositing",
];

/// Markers that rule a page out: it runs script, waits for a signal, or needs a nested
/// browsing context or a plugin the engine does not have.
const REFUSED: [&str; 7] = [
    "<script",
    "reftest-wait",
    "<iframe",
    "<object",
    "<embed",
    "<frame",
    "<svg",
];

/// One URL a file refers to, as written, and the file it names inside the checkout.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Reference {
    written: String,
    target: PathBuf,
}

/// A path with `.` and `..` folded, or `None` when it climbs above its start.
fn normalise(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            Component::Normal(part) => out.push(part),
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(out)
}

/// The checkout-relative file a URL written in `from` (itself checkout-relative) names; `None`
/// for a fragment, `data:` URL or other non-file URL; an error for a remote one.
fn resolve(from: &Path, url: &str) -> Result<Option<PathBuf>> {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    if url.is_empty() || url.starts_with('#') || lower.starts_with("data:") {
        return Ok(None);
    }
    if lower.starts_with("http:") || lower.starts_with("https:") || url.starts_with("//") {
        bail!("remote resource {url}");
    }
    if lower.contains(':') {
        bail!("unsupported URL {url}");
    }
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let path = path.replace("%20", " ");
    let joined = path.strip_prefix('/').map_or_else(
        || from.parent().unwrap_or_else(|| Path::new("")).join(&path),
        PathBuf::from,
    );
    normalise(&joined)
        .map(Some)
        .with_context(|| format!("{url} leaves the checkout"))
}

/// The URLs inside `url(...)` and `@import "..."` in CSS text.
fn css_urls(css: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = css;
    while let Some(at) = rest.find("url(") {
        let after = rest.get(at + 4..).unwrap_or_default();
        let end = after.find(')').unwrap_or(after.len());
        let inner = after.get(..end).unwrap_or_default().trim();
        out.push(inner.trim_matches(['"', '\'']).to_owned());
        rest = after.get(end..).unwrap_or_default();
    }
    let mut rest = css;
    while let Some(at) = rest.find("@import") {
        let after = rest.get(at + 7..).unwrap_or_default().trim_start();
        if let Some(quote @ ('"' | '\'')) = after.chars().next() {
            let inner = after.get(1..).unwrap_or_default();
            if let Some(close) = inner.find(quote) {
                out.push(inner.get(..close).unwrap_or_default().to_owned());
            }
        }
        rest = after;
    }
    out
}

/// What an HTML page refers to: its stylesheets, images and the URLs in its CSS, and its
/// `rel=match` / `rel=mismatch` references.
fn html_urls(html: &str) -> (Vec<String>, Vec<String>) {
    let mut deps = Vec::new();
    let mut references = Vec::new();
    for link in start_tags(html, "link") {
        let rel = link
            .get("rel")
            .map_or_else(String::new, |r| r.to_ascii_lowercase());
        let Some(href) = link.get("href") else {
            continue;
        };
        let tokens: Vec<&str> = rel.split_ascii_whitespace().collect();
        if tokens.contains(&"stylesheet") {
            deps.push(href.clone());
        } else if tokens.contains(&"match") || tokens.contains(&"mismatch") {
            references.push(href.clone());
        }
    }
    for tag in ["img", "source", "video", "audio", "input"] {
        for attrs in start_tags(html, tag) {
            deps.extend(attrs.get("src").cloned());
        }
    }
    deps.extend(css_urls(html));
    (deps, references)
}

/// Reads a text file of the checkout, refusing anything that is not UTF-8.
fn read_text(checkout: &Path, relative: &Path) -> Result<String> {
    let path = checkout.join(relative);
    std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))
}

/// True for a file whose URLs the importer follows and rewrites.
fn is_text(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e, "html" | "htm" | "xht" | "css"))
}

/// Everything a page needs, itself included, with the URLs each text file writes. Fails when
/// any of it is missing or not allowed.
fn closure(
    checkout: &Path,
    page: &Path,
    files: &mut BTreeMap<PathBuf, Vec<Reference>>,
) -> Result<()> {
    let mut queue = vec![page.to_path_buf()];
    while let Some(file) = queue.pop() {
        if files.contains_key(&file) {
            continue;
        }
        if !checkout.join(&file).is_file() {
            bail!("missing {}", file.display());
        }
        let mut written = Vec::new();
        if is_text(&file) {
            let text = read_text(checkout, &file)?;
            let urls = if file.extension().is_some_and(|e| e == "css") {
                css_urls(&text)
            } else {
                // The reference link is rewritten like any other URL: it can start at the root.
                let (mut urls, references) = html_urls(&text);
                urls.extend(references);
                urls
            };
            for url in urls {
                if let Some(target) = resolve(&file, &url)? {
                    queue.push(target.clone());
                    written.push(Reference {
                        written: url,
                        target,
                    });
                }
            }
        }
        files.insert(file, written);
    }
    Ok(())
}

/// Why `test` cannot be taken, or what it needs and its reference.
fn qualify(checkout: &Path, test: &Path) -> Result<(BTreeMap<PathBuf, Vec<Reference>>, PathBuf)> {
    let html = read_text(checkout, test)?;
    let lower = html.to_ascii_lowercase();
    if let Some(marker) = REFUSED.iter().find(|m| lower.contains(*m)) {
        bail!("uses {marker}");
    }
    let (_, references) = html_urls(&html);
    let [reference] = references.as_slice() else {
        bail!("needs exactly one reference, has {}", references.len());
    };
    let reference = resolve(test, reference)?.context("reference is not a file")?;
    let reference_html = read_text(checkout, &reference)?;
    let reference_lower = reference_html.to_ascii_lowercase();
    if let Some(marker) = REFUSED.iter().find(|m| reference_lower.contains(*m)) {
        bail!("reference uses {marker}");
    }
    if !html_urls(&reference_html).1.is_empty() {
        bail!("reference is itself a reftest");
    }
    let mut files = BTreeMap::new();
    closure(checkout, test, &mut files)?;
    closure(checkout, &reference, &mut files)?;
    Ok((files, reference))
}

/// The reftests below `dir` (checkout-relative), sorted: HTML files with a `rel=match` or
/// `rel=mismatch` link.
fn candidates(checkout: &Path, dir: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let listing = std::fs::read_dir(checkout.join(&current))
            .with_context(|| format!("listing {}", current.display()))?;
        for entry in listing {
            let entry = entry?;
            let relative = current.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                stack.push(relative);
            } else if relative
                .extension()
                .is_some_and(|e| e == "html" || e == "htm")
                && let Ok(text) = read_text(checkout, &relative)
                && !html_urls(&text).1.is_empty()
            {
                out.push(relative);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// `count` items spread evenly over `items`, in order.
fn spread<T: Clone>(items: &[T], count: usize) -> Vec<T> {
    if items.len() <= count {
        return items.to_vec();
    }
    (0..count)
        .filter_map(|i| items.get(i * items.len() / count).cloned())
        .collect()
}

/// `target` relative to the directory of `from`, both checkout-relative, with `/` separators.
fn relative_url(from: &Path, target: &Path) -> String {
    let from: Vec<_> = from
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .components()
        .collect();
    let to: Vec<_> = target.components().collect();
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> = vec!["..".to_owned(); from.len() - shared];
    parts.extend(
        to.iter()
            .skip(shared)
            .map(|c| c.as_os_str().to_string_lossy().into_owned()),
    );
    parts.join("/")
}

/// `text` with every URL that starts at the WPT root rewritten relative to `file`.
///
/// `text` is the content of the HTML or CSS file at checkout-relative `file`. The harness
/// serves files from one directory with no server, so `/fonts/Ahem.ttf` would not resolve.
/// `fetch_wpt_fonts` applies the same rewrite to what it downloads.
///
/// # Errors
///
/// Returns an error for a URL that leaves the checkout or names a remote resource.
///
/// ```
/// use std::path::Path;
/// use sparklemotion_conformance::import::localise;
///
/// let css = "@font-face { src: url('/fonts/Ahem.ttf') }";
/// let local = localise(Path::new("fonts/ahem.css"), css).expect("local URLs");
/// assert_eq!(local, "@font-face { src: url('Ahem.ttf') }");
/// ```
pub fn localise(file: &Path, text: &str) -> Result<String> {
    let urls = if file.extension().is_some_and(|e| e == "css") {
        css_urls(text)
    } else {
        let (mut urls, references) = html_urls(text);
        urls.extend(references);
        urls
    };
    let mut rewrites = BTreeSet::new();
    for url in urls.into_iter().filter(|u| u.starts_with('/')) {
        if let Some(target) = resolve(file, &url)? {
            rewrites.insert((url.clone(), relative_url(file, &target)));
        }
    }
    let mut text = text.to_owned();
    for (written, relative) in rewrites {
        for quote in ['"', '\'', '('] {
            let close = if quote == '(' { ')' } else { quote };
            text = text.replace(
                &format!("{quote}{written}{close}"),
                &format!("{quote}{relative}{close}"),
            );
        }
        // Unquoted attribute values.
        text = text.replace(&format!("={written} "), &format!("={relative} "));
        text = text.replace(&format!("={written}>"), &format!("={relative}>"));
    }
    Ok(text)
}

/// What one import chose.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    /// Tests per area, checkout-relative.
    pub tests: BTreeMap<String, Vec<PathBuf>>,
    /// Every file to copy, with the URLs to rewrite in it.
    files: BTreeMap<PathBuf, Vec<Reference>>,
}

impl Selection {
    /// How many files the import copies.
    #[must_use]
    pub fn file_count(&self) -> usize {
        self.files.len()
    }
}

/// Picks up to `per_area` qualifying tests from each of [`AREAS`] in `checkout`.
///
/// # Errors
///
/// Returns an error when an area directory cannot be listed.
pub fn select(checkout: &Path, per_area: usize) -> Result<Selection> {
    let mut selection = Selection::default();
    for area in AREAS {
        let mut qualified = Vec::new();
        for test in candidates(checkout, Path::new(area))? {
            if let Ok(found) = qualify(checkout, &test) {
                qualified.push((test, found));
            }
        }
        let chosen = spread(&qualified, per_area);
        let name = area.rsplit('/').next().unwrap_or(area).to_owned();
        let tests = selection.tests.entry(name).or_default();
        for (test, (files, _)) in chosen {
            tests.push(test);
            selection.files.extend(files);
        }
    }
    Ok(selection)
}

/// Copies `selection` from `checkout` into `out` (the fixtures' `wpt/` directory, replaced),
/// with root-relative URLs rewritten, and writes `MANIFEST` and WPT's licence.
///
/// # Errors
///
/// Returns an error when a file cannot be read or written.
pub fn write(checkout: &Path, selection: &Selection, out: &Path, source: &str) -> Result<()> {
    if out.exists() {
        std::fs::remove_dir_all(out).with_context(|| format!("clearing {}", out.display()))?;
    }
    for file in selection.files.keys() {
        let destination = out.join(file);
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if is_text(file) {
            let text = localise(file, &read_text(checkout, file)?)?;
            std::fs::write(&destination, text)?;
        } else {
            std::fs::copy(checkout.join(file), &destination)?;
        }
    }
    let mut manifest = format!(
        "# Curated web-platform-tests reftests, written by import_wpt; do not edit.\n# Source: {source}\n"
    );
    for tests in selection.tests.values() {
        for test in tests {
            manifest.push_str(&test.to_string_lossy().replace('\\', "/"));
            manifest.push('\n');
        }
    }
    std::fs::write(out.join("MANIFEST"), manifest)?;
    // Font files stay out of git; this list is what `fetch_wpt_fonts` restores.
    let mut fonts = String::from(
        "# Font files the imported tests use, kept out of git; restore them with\n\
         # `cargo run -p sparklemotion_conformance --bin fetch_wpt_fonts`.\n",
    );
    for file in selection
        .files
        .keys()
        .filter(|f| crate::fonts::kept_out_of_git(f))
    {
        fonts.push_str(&file.to_string_lossy().replace('\\', "/"));
        fonts.push('\n');
    }
    std::fs::write(out.join("FONT-FILES"), fonts)?;
    std::fs::copy(checkout.join("LICENSE.md"), out.join("LICENSE.md"))
        .context("copying WPT's LICENSE.md")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_resolve_inside_the_checkout_or_are_refused() {
        let from = Path::new("css/a/test.html");
        let ok = |url| resolve(from, url).expect("allowed");
        assert_eq!(ok("b.png"), Some(PathBuf::from("css/a/b.png")));
        assert_eq!(
            ok("../support/c.css?x#y"),
            Some(PathBuf::from("css/support/c.css"))
        );
        assert_eq!(ok("/fonts/Ahem.ttf"), Some(PathBuf::from("fonts/Ahem.ttf")));
        assert_eq!(ok("#frag"), None);
        assert_eq!(ok("data:image/png;base64,AA"), None);
        assert!(resolve(from, "https://example.com/x.png").is_err());
        assert!(resolve(from, "//example.com/x.png").is_err());
        assert!(resolve(from, "../../../up.css").is_err());
    }

    #[test]
    fn html_and_css_urls_are_found() {
        let html = r#"<link rel=stylesheet href="s.css"><link rel="match" href="r.html">
            <link rel=help href="https://drafts.csswg.org/"><img src=i.png>
            <style>@import "x.css"; div { background: url('/images/g.png') }</style>"#;
        let (deps, refs) = html_urls(html);
        assert_eq!(refs, ["r.html"]);
        assert_eq!(deps, ["s.css", "i.png", "/images/g.png", "x.css"]);
    }

    #[test]
    fn relative_urls_climb_to_the_shared_directory() {
        assert_eq!(
            relative_url(Path::new("css/a/t.html"), Path::new("fonts/Ahem.ttf")),
            "../../fonts/Ahem.ttf"
        );
        assert_eq!(
            relative_url(Path::new("css/a/t.html"), Path::new("css/a/b/c.png")),
            "b/c.png"
        );
    }

    #[test]
    fn spread_keeps_order_and_reaches_the_end() {
        let items: Vec<u32> = (0..10).collect();
        assert_eq!(spread(&items, 3), [0, 3, 6]);
        assert_eq!(spread(&items, 20), items);
    }
}
