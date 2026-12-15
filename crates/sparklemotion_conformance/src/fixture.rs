//! Finding fixtures on disk and reading what they declare about themselves.
//!
//! The fixtures directory holds three kinds:
//!
//! - `wpt/`: web-platform-tests reftests, imported by `import_wpt` in WPT's own tree layout and
//!   listed in `wpt/MANIFEST`. A test and its `<link rel=match>` reference are both rendered by
//!   Sparklemotion; they should look the same. Its area is the WPT directory (`css-flexbox`).
//! - `chrome/<area>/<name>.html`: Sparklemotion's own pages, compared with `<name>.png`, a screenshot
//!   `chrome_refs` took in headless Chrome.
//! - `paint/<name>.json`: a serialised display list, painted by the paint backend alone and
//!   compared with `<name>.png`. Its area is `paint`.
//!
//! References are per platform: `<name>.png` is macOS (Metal, CoreText, Chrome on macOS) and
//! `<name>.linux.png` is Linux (wgpu, cosmic-text, Chrome on Linux), because each platform draws
//! text and gradients its own way.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use crate::compare::Tolerance;

/// The viewport every fixture uses unless it asks for another, as in WPT.
pub const DEFAULT_SIZE: (u32, u32) = (800, 600);

/// What a fixture is compared with.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// A WPT reftest: equal to (`mismatch == false`) or different from its reference page.
    Wpt {
        /// The reference page.
        reference: PathBuf,
        /// True for `rel=mismatch`: the test passes when the two differ.
        mismatch: bool,
    },
    /// An HTML page compared with a Chrome screenshot.
    Chrome {
        /// The screenshot.
        png: PathBuf,
    },
    /// A display list compared with a blessed image.
    Paint {
        /// The blessed image.
        png: PathBuf,
    },
    /// A page from a CSS guide, put into a state and compared with a Chrome screenshot of the
    /// same page in the same state.
    Recipe {
        /// The screenshot.
        png: PathBuf,
        /// What the reader has done to the page before the frame is taken.
        state: crate::recipe::State,
    },
}

/// One test.
#[derive(Debug, Clone, PartialEq)]
pub struct Fixture {
    /// The path below the fixtures directory, with `/` separators: the test's name in reports.
    pub id: String,
    /// The area it counts towards.
    pub area: String,
    /// The file that is rendered.
    pub path: PathBuf,
    /// What it is compared with.
    pub kind: Kind,
    /// How far the rendering may stray.
    pub tolerance: Tolerance,
    /// The viewport in CSS pixels.
    pub size: (u32, u32),
}

/// The attributes of every `<tag ...>` start tag in `html`, names lowercased. A small scanner,
/// enough for the `<link>` and `<meta>` lines of a test's head; it does not parse HTML.
///
/// ```
/// use sparklemotion_conformance::fixture::start_tags;
///
/// let tags = start_tags(r#"<LINK rel="match" href='a-ref.html'><meta name=fuzzy content="0-2;0-9">"#, "link");
/// assert_eq!(tags.len(), 1);
/// assert_eq!(tags[0].get("href").map(String::as_str), Some("a-ref.html"));
/// ```
#[must_use]
pub fn start_tags(html: &str, tag: &str) -> Vec<BTreeMap<String, String>> {
    let lower = html.to_ascii_lowercase();
    let open = format!("<{tag}");
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = lower.get(from..).and_then(|rest| rest.find(&open)) {
        let start = from + at + open.len();
        // `<linker>` is not `<link>`.
        if !lower
            .get(start..)
            .and_then(|rest| rest.chars().next())
            .is_some_and(|c| c.is_ascii_whitespace() || c == '>' || c == '/')
        {
            from = start;
            continue;
        }
        let Some(end) = html.get(start..).and_then(tag_end) else {
            break;
        };
        out.push(attributes(html.get(start..start + end).unwrap_or_default()));
        from = start + end;
    }
    out
}

/// Where the tag that starts `text` ends, skipping `>` inside quoted values.
fn tag_end(text: &str) -> Option<usize> {
    let mut quote = None;
    for (at, c) in text.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => return Some(at),
            _ => {}
        }
    }
    None
}

/// An attribute value at the start of `text`, quoted or not, and what follows it.
fn value(text: &str) -> (&str, &str) {
    if let Some(quote @ ('"' | '\'')) = text.chars().next() {
        let inner = text.get(1..).unwrap_or_default();
        let close = inner.find(quote).unwrap_or(inner.len());
        return (
            inner.get(..close).unwrap_or_default(),
            inner.get(close + 1..).unwrap_or_default(),
        );
    }
    let end = text
        .find(|c: char| c.is_ascii_whitespace())
        .unwrap_or(text.len());
    text.split_at(end)
}

/// The attributes inside a start tag, names lowercased.
fn attributes(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut rest = text.trim_start_matches('/').trim();
    while !rest.is_empty() {
        let name_end = rest
            .find(|c: char| c.is_ascii_whitespace() || c == '=' || c == '/')
            .unwrap_or(rest.len());
        let (name, after) = rest.split_at(name_end);
        let after = after.trim_start();
        let (value, after) = after
            .strip_prefix('=')
            .map_or(("", after), |after| value(after.trim_start()));
        if !name.is_empty() {
            out.entry(name.to_ascii_lowercase())
                .or_insert_with(|| value.to_owned());
        }
        rest = after.trim_start_matches('/').trim_start();
        if name.is_empty() {
            // A stray character; skip it so the loop always advances.
            rest = rest.get(1..).unwrap_or_default();
        }
    }
    out
}

/// The `content` of `<meta name=...>`.
fn meta(html: &str, name: &str) -> Option<String> {
    start_tags(html, "meta")
        .into_iter()
        .find(|attrs| {
            attrs
                .get("name")
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        })
        .and_then(|attrs| attrs.get("content").cloned())
}

/// The tolerance a page declares with `<meta name=fuzzy>`, or none.
fn page_tolerance(html: &str) -> Result<Tolerance> {
    meta(html, "fuzzy").map_or(Ok(Tolerance::EXACT), |content| {
        Tolerance::parse(&content)
            .with_context(|| format!("unreadable <meta name=fuzzy content={content:?}>"))
    })
}

/// The viewport a page asks for with `<meta name=sparklemotion-size content="400x300">`.
///
/// # Errors
///
/// Returns an error for a size that does not read as `WIDTHxHEIGHT`.
pub fn page_size(html: &str) -> Result<(u32, u32)> {
    let Some(content) = meta(html, "sparklemotion-size") else {
        return Ok(DEFAULT_SIZE);
    };
    let (w, h) = content
        .split_once('x')
        .with_context(|| format!("sparklemotion-size {content:?} is not WIDTHxHEIGHT"))?;
    Ok((w.trim().parse()?, h.trim().parse()?))
}

/// `path` relative to `root` with `/` separators.
fn id_of(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Every fixture under `root`, sorted by id.
///
/// # Errors
///
/// Returns an error for an unreadable directory or file, a WPT test without a reference, or a
/// Chrome or paint fixture without its image.
pub fn discover(root: &Path) -> Result<Vec<Fixture>> {
    let mut out = Vec::new();
    out.extend(wpt(root)?);
    out.extend(chrome(root)?);
    out.extend(paint(root)?);
    out.extend(recipes(root)?);
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

/// The recipe pages under `recipes/`.
fn recipes(root: &Path) -> Result<Vec<Fixture>> {
    let dir = root.join("recipes");
    if !dir.exists() {
        return Ok(Vec::new());
    }
    files(&dir, "html")?
        .into_iter()
        .map(|path| recipe_fixture(root, &path))
        .collect()
}

/// One recipe page, compared with a Chrome screenshot of it in the same state.
///
/// # Errors
///
/// Returns an error when the page cannot be read or declares an unreadable size, tolerance or
/// state.
pub fn recipe_fixture(root: &Path, page: &Path) -> Result<Fixture> {
    let html =
        std::fs::read_to_string(page).with_context(|| format!("reading {}", page.display()))?;
    let state =
        crate::recipe::State::parse(&meta(&html, "sparklemotion-recipe").unwrap_or_default())
            .with_context(|| format!("{} declares an unreadable state", page.display()))?;
    Ok(Fixture {
        id: id_of(root, page),
        area: "recipes".to_owned(),
        path: page.to_path_buf(),
        kind: Kind::Recipe {
            png: reference_png(page),
            state,
        },
        tolerance: page_tolerance(&html)?,
        size: page_size(&html)?,
    })
}

/// The WPT tests `wpt/MANIFEST` lists.
fn wpt(root: &Path) -> Result<Vec<Fixture>> {
    let dir = root.join("wpt");
    let manifest = dir.join("MANIFEST");
    if !manifest.exists() {
        return Ok(Vec::new());
    }
    let listed = std::fs::read_to_string(&manifest)
        .with_context(|| format!("reading {}", manifest.display()))?;
    listed
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| wpt_fixture(root, &dir.join(line)))
        .collect()
}

/// One WPT reftest.
///
/// # Errors
///
/// Returns an error when the file cannot be read or names no reference.
pub fn wpt_fixture(root: &Path, path: &Path) -> Result<Fixture> {
    let html =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let (href, mismatch) = start_tags(&html, "link")
        .into_iter()
        .find_map(|attrs| {
            let rel = attrs.get("rel")?.to_ascii_lowercase();
            let href = attrs.get("href")?.clone();
            rel.split_ascii_whitespace().find_map(|token| match token {
                "match" => Some((href.clone(), false)),
                "mismatch" => Some((href.clone(), true)),
                _ => None,
            })
        })
        .with_context(|| format!("{} has no <link rel=match>", path.display()))?;
    let reference = path.parent().unwrap_or(root).join(href);
    let area = path
        .strip_prefix(root.join("wpt"))
        .ok()
        .and_then(|p| p.components().nth(1))
        .map_or_else(
            || "wpt".to_owned(),
            |c| c.as_os_str().to_string_lossy().into_owned(),
        );
    Ok(Fixture {
        id: id_of(root, path),
        area,
        path: path.to_path_buf(),
        kind: Kind::Wpt {
            reference,
            mismatch,
        },
        tolerance: page_tolerance(&html)?,
        size: DEFAULT_SIZE,
    })
}

/// The files with `extension` directly inside `dir`, sorted.
fn files(dir: &Path, extension: &str) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("listing {}", dir.display()))? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == extension) {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

/// The subdirectories of `dir`, sorted.
fn subdirectories(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("listing {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

/// The pages under `chrome/`.
fn chrome(root: &Path) -> Result<Vec<Fixture>> {
    let dir = root.join("chrome");
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for area in subdirectories(&dir)? {
        for page in files(&area, "html")? {
            out.push(chrome_fixture(root, &page)?);
        }
    }
    Ok(out)
}

/// One page compared with a Chrome screenshot next to it.
///
/// # Errors
///
/// Returns an error when the page cannot be read or declares an unreadable size or tolerance.
pub fn chrome_fixture(root: &Path, page: &Path) -> Result<Fixture> {
    let html =
        std::fs::read_to_string(page).with_context(|| format!("reading {}", page.display()))?;
    let area = page
        .parent()
        .and_then(Path::file_name)
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    Ok(Fixture {
        id: id_of(root, page),
        area,
        path: page.to_path_buf(),
        kind: Kind::Chrome {
            png: reference_png(page),
        },
        tolerance: page_tolerance(&html)?,
        size: page_size(&html)?,
    })
}

/// The display lists under `paint/`.
fn paint(root: &Path) -> Result<Vec<Fixture>> {
    let dir = root.join("paint");
    if !dir.exists() {
        return Ok(Vec::new());
    }
    files(&dir, "json")?
        .into_iter()
        .map(|path| paint_fixture(root, &path))
        .collect()
}

/// One display list compared with the image next to it.
///
/// # Errors
///
/// Returns an error when the file cannot be read or parsed.
pub fn paint_fixture(root: &Path, path: &Path) -> Result<Fixture> {
    let scene = crate::paint::PaintScene::read(path)?;
    if scene.width == 0 || scene.height == 0 {
        bail!("{} has an empty viewport", path.display());
    }
    Ok(Fixture {
        id: id_of(root, path),
        area: "paint".to_owned(),
        path: path.to_path_buf(),
        kind: Kind::Paint {
            png: reference_png(path),
        },
        tolerance: scene.tolerance()?,
        size: (scene.width, scene.height),
    })
}

/// The reference image beside `source` for this platform: `<name>.png` on macOS, and
/// `<name>.<os>.png` elsewhere, since each platform draws text and gradients its own way.
///
/// ```
/// use std::path::Path;
/// use sparklemotion_conformance::fixture::reference_png;
///
/// let png = reference_png(Path::new("paint/fills.json"));
/// assert!(png.to_string_lossy().ends_with(".png"));
/// ```
#[must_use]
pub fn reference_png(source: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        source.with_extension("png")
    } else {
        source.with_extension(format!("{}.png", std::env::consts::OS))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_tags_reads_quoted_unquoted_and_bare_attributes() {
        let html = r#"<head><link rel="match mismatch" href=a.html hidden>
            <linkage><META NAME='fuzzy' content="x > y"></head>"#;
        let links = start_tags(html, "link");
        assert_eq!(links.len(), 1, "<linkage> is another tag");
        assert_eq!(
            links[0].get("rel").map(String::as_str),
            Some("match mismatch")
        );
        assert_eq!(links[0].get("href").map(String::as_str), Some("a.html"));
        assert_eq!(links[0].get("hidden").map(String::as_str), Some(""));
        assert_eq!(meta(html, "fuzzy").as_deref(), Some("x > y"));
    }

    #[test]
    fn page_size_defaults_and_reads_the_meta() {
        assert_eq!(page_size("<p>").expect("default"), DEFAULT_SIZE);
        assert_eq!(
            page_size("<meta name=sparklemotion-size content=\"320x200\">").expect("size"),
            (320, 200)
        );
        assert!(page_size("<meta name=sparklemotion-size content=big>").is_err());
    }
}
