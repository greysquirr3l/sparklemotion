//! Resource loading for stylesheets, images, and fonts the document refers to.
//!
//! The caller supplies a [`ResourceLoader`]. Two are provided: [`FileLoader`], which serves
//! only files under one canonicalised directory, and [`EmbeddedLoader`], which serves bytes
//! compiled into the program. There is no network loader: `http` and `https` URLs fail with
//! [`LoadError::NetworkDisabled`] before any loader sees them. `javascript:` URLs fail with
//! [`LoadError::ScriptUrl`] and `data:` URLs are decoded by the engine within a size cap, so
//! neither reaches a loader either. `docs/security.md` has the full order of checks.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use blitz_traits::net::Url;

use super::limits::{Exceeded, LimitKind};

/// Why a resource did not load. Carries the URL or path involved.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LoadError {
    /// The URL uses a network scheme and this engine does not fetch over the network.
    #[error("{url}: network access is disabled")]
    NetworkDisabled {
        /// The requested URL.
        url: String,
    },
    /// The document asked for a resource but no loader was supplied.
    #[error("{url}: no resource loader is configured")]
    NoLoader {
        /// The requested URL.
        url: String,
    },
    /// The loader does not serve this URL scheme.
    #[error("{url}: scheme is not served by this loader")]
    UnsupportedScheme {
        /// The requested URL.
        url: String,
    },
    /// The loader has nothing at this URL.
    #[error("{url}: not found")]
    NotFound {
        /// The requested URL.
        url: String,
    },
    /// The path resolves outside the directory the file loader is confined to. It carries the
    /// URL that was asked for and nothing about where it resolved to: the resolved path would
    /// tell a document whether a file exists outside the directory.
    #[error("{url}: outside the allowed directory")]
    OutsideRoot {
        /// The requested URL.
        url: String,
    },
    /// A URL in the document, or the target of an `@import`, does not resolve against the
    /// document's base URL (or is empty). Blitz panics on such a value, so the attribute or
    /// rule is dropped before the engine sees it.
    #[error("{url:?} cannot be resolved against the document's base URL; it was dropped")]
    Unresolvable {
        /// The value as written, cut short when very long.
        url: String,
    },
    /// The URL cannot be turned into a file path.
    #[error("{url}: not a usable file path")]
    InvalidPath {
        /// The requested URL.
        url: String,
    },
    /// The resource is larger than the configured limit.
    #[error("{url}: {size} bytes is over the limit of {limit}")]
    TooLarge {
        /// The requested URL.
        url: String,
        /// The resource size.
        size: u64,
        /// The configured limit.
        limit: usize,
    },
    /// The URL runs script (`javascript:`, `vbscript:`). Sparklemotion never runs script, and such a
    /// URL is refused before any loader sees it.
    #[error("{url}: script URLs are not allowed")]
    ScriptUrl {
        /// The requested URL.
        url: String,
    },
    /// A configured limit (other than a resource's size) stopped the load. See
    /// [`LimitKind`] for which ones can.
    #[error("{url}: {limit} is {observed}, over the limit of {max}")]
    LimitExceeded {
        /// The requested URL.
        url: String,
        /// The limit that tripped.
        limit: LimitKind,
        /// The measured value.
        observed: u64,
        /// The configured limit.
        max: u64,
    },
    /// The bytes arrived but are not usable as what the document asked for: a font whose
    /// header does not hold together, or an image the decoder rejected. The document renders
    /// without it.
    #[error("{url}: not a usable {what}")]
    Undecodable {
        /// The requested URL.
        url: String,
        /// `"font"` or `"image"`.
        what: &'static str,
    },
    /// Reading failed.
    #[error("{url}: read failed ({kind})")]
    Io {
        /// The requested URL.
        url: String,
        /// The operating system error class.
        kind: std::io::ErrorKind,
    },
    /// The document produced more failures than the engine keeps; this many were not
    /// recorded. It only ever ends the list `take_resource_errors` returns.
    #[error("{dropped} further resource errors were not recorded")]
    Overflow {
        /// How many failures were dropped.
        dropped: usize,
    },
}

/// The longest URL text kept in an error. A document can carry URLs as long as its own source,
/// and the error log keeps hundreds of them.
const MAX_URL_IN_ERROR: usize = 256;

/// Shortens URL text for an error, on a character boundary.
pub(super) fn shorten(text: &str) -> String {
    if text.len() <= MAX_URL_IN_ERROR {
        return text.to_owned();
    }
    let cut = (0..=MAX_URL_IN_ERROR)
        .rev()
        .find(|i| text.is_char_boundary(*i))
        .unwrap_or(0);
    format!("{}...", text.get(..cut).unwrap_or_default())
}

impl LoadError {
    /// A [`LoadError::LimitExceeded`] for `url`.
    pub(super) fn exceeded(url: &str, e: Exceeded) -> Self {
        Self::LimitExceeded {
            url: shorten(url),
            limit: e.limit,
            observed: e.observed,
            max: e.max,
        }
    }
}

/// A parsed absolute URL a loader is asked for.
///
/// Parsing is where a URL is judged: text that is not an absolute URL, and URLs that run
/// script, never become a `ResourceUrl`, so no loader has to defend against them. Network
/// and `data:` URLs do parse; the engine answers those itself and never passes them to a
/// loader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceUrl(Url);

impl ResourceUrl {
    /// Parses an absolute URL.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::InvalidPath`] when the text is not an absolute URL, and
    /// [`LoadError::ScriptUrl`] for `javascript:` and `vbscript:` URLs.
    pub fn parse(text: &str) -> Result<Self, LoadError> {
        let url = Url::parse(text).map_err(|_| LoadError::InvalidPath { url: shorten(text) })?;
        Self::from_url(url)
    }

    /// Wraps an already parsed URL, applying the same checks as [`parse`](Self::parse).
    pub(super) fn from_url(url: Url) -> Result<Self, LoadError> {
        if matches!(url.scheme(), "javascript" | "vbscript") {
            return Err(LoadError::ScriptUrl {
                url: shorten(url.as_str()),
            });
        }
        Ok(Self(url))
    }

    /// The URL text as an error carries it, cut short if it is very long.
    pub(super) fn label(&self) -> String {
        shorten(self.0.as_str())
    }

    /// The URL scheme, lower case.
    #[must_use]
    pub fn scheme(&self) -> &str {
        self.0.scheme()
    }

    /// The URL path, percent-encoded, starting with `/` for hierarchical URLs.
    #[must_use]
    pub fn path(&self) -> &str {
        self.0.path()
    }

    /// The file this URL names, when it names one.
    ///
    /// `None` when the URL does not name a file, or names one that cannot be written as a
    /// path. The path is the one the file is at: a Windows URL carries its drive letter in
    /// the path, and this drops it back where the path expects it.
    #[must_use]
    pub fn file_path(&self) -> Option<PathBuf> {
        self.0.to_file_path().ok()
    }

    /// The URL as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

/// Supplies the bytes behind a URL the document refers to.
///
/// Implementations must return [`LoadError::UnsupportedScheme`] for schemes they do not
/// serve, so a [`ChainLoader`] can try the next one, and must refuse a resource larger than
/// `max_bytes` with [`LoadError::TooLarge`].
///
/// ```
/// # #[cfg(feature = "document")]
/// # {
/// use sparklemotion::adapters::secondary::engine::{
///     EngineDocument, EngineOptions, LoadError, ResourceLoader, ResourceUrl,
/// };
///
/// /// Serves one stylesheet for any `app:` URL.
/// struct AppSheet;
/// impl ResourceLoader for AppSheet {
///     fn load(&self, url: &ResourceUrl, _max_bytes: Option<usize>) -> Result<Vec<u8>, LoadError> {
///         if url.scheme() == "app" {
///             Ok(b"#a{height:12px}".to_vec())
///         } else {
///             Err(LoadError::UnsupportedScheme { url: url.as_str().to_owned() })
///         }
///     }
/// }
///
/// let options = EngineOptions::default()
///     .with_base_url("app://host/index.html")
///     .with_loader(AppSheet);
/// let html = "<head><link rel=stylesheet href=a.css></head><body><div id=a></div></body>";
/// let mut doc = EngineDocument::from_html(html, options).expect("parses");
/// doc.resolve(0.0);
/// let a = doc.element_by_id("a").expect("a");
/// assert_eq!(doc.rect_of(a).expect("box").size.height.0, 12.0);
/// # }
/// ```
pub trait ResourceLoader: Send + Sync + 'static {
    /// Loads the resource at `url`.
    ///
    /// # Errors
    ///
    /// Returns a [`LoadError`] naming the URL when the resource cannot be served.
    fn load(&self, url: &ResourceUrl, max_bytes: Option<usize>) -> Result<Vec<u8>, LoadError>;
}

/// Serves `file:` URLs from one directory and nothing else.
///
/// The directory and every requested path are canonicalised, so `..` segments, percent-encoded
/// separators and symlinks cannot reach outside it. A path that exists is checked after
/// canonicalisation, so a symlink inside the directory that points out is refused. The check
/// and the read are separate steps; a process that can rename files inside the directory
/// concurrently could still race them.
#[derive(Debug, Clone)]
pub struct FileLoader {
    root: PathBuf,
}

impl FileLoader {
    /// Confines the loader to `root`.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::Io`] when `root` does not exist or cannot be canonicalised.
    pub fn new(root: impl AsRef<Path>) -> Result<Self, LoadError> {
        let root = root.as_ref();
        let root = std::fs::canonicalize(root).map_err(|e| LoadError::Io {
            url: root.display().to_string(),
            kind: e.kind(),
        })?;
        Ok(Self { root })
    }

    /// The canonical directory files are served from.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }
}

impl ResourceLoader for FileLoader {
    fn load(&self, url: &ResourceUrl, max_bytes: Option<usize>) -> Result<Vec<u8>, LoadError> {
        let text = url.label();
        if url.scheme() != "file" {
            return Err(LoadError::UnsupportedScheme { url: text });
        }
        let requested = url
            .0
            .to_file_path()
            .map_err(|()| LoadError::InvalidPath { url: text.clone() })?;
        let path = std::fs::canonicalize(&requested).map_err(|e| match e.kind() {
            // A path that does not exist cannot be canonicalised. Without this check, "not
            // found" for a path outside the directory and "outside" for one that exists would
            // tell a document which files exist elsewhere.
            std::io::ErrorKind::NotFound if !lexically_inside(&self.root, &requested) => {
                LoadError::OutsideRoot { url: text.clone() }
            }
            std::io::ErrorKind::NotFound => LoadError::NotFound { url: text.clone() },
            kind => LoadError::Io {
                url: text.clone(),
                kind,
            },
        })?;
        if !path.starts_with(&self.root) {
            return Err(LoadError::OutsideRoot { url: text });
        }
        let io = |e: std::io::Error| LoadError::Io {
            url: text.clone(),
            kind: e.kind(),
        };
        // Look before opening: opening a FIFO for reading blocks until a writer shows up, so a
        // `mkfifo` inside the directory would hang the load for good.
        if !std::fs::metadata(&path).map_err(io)?.is_file() {
            return Err(LoadError::InvalidPath { url: text.clone() });
        }
        let file = open_regular(&path).map_err(io)?;
        // The path could have been swapped for a FIFO or device after the look above. The open
        // did not block (see `open_regular`), and this checks the file that was really opened.
        let meta = file.metadata().map_err(io)?;
        if !meta.is_file() {
            return Err(LoadError::InvalidPath { url: text.clone() });
        }
        check_size(&text, meta.len(), max_bytes)?;
        // The size above can be stale if the file grows; the read itself is bounded too.
        let cap = max_bytes.map_or(u64::MAX, |m| u64::try_from(m).unwrap_or(u64::MAX));
        let mut bytes = Vec::new();
        file.take(cap.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(io)?;
        check_size(&text, bytes.len() as u64, max_bytes)?;
        Ok(bytes)
    }
}

/// True when `path`, with `.` and `..` resolved by text alone, is under `root`.
fn lexically_inside(root: &Path, path: &Path) -> bool {
    use std::ffi::OsString;
    use std::path::{Component, Prefix};
    // `C:` and the verbatim `\\?\C:` that canonicalising gives name the same drive.
    let key = |part: Component<'_>| match part {
        Component::Prefix(p) => match p.kind() {
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) => {
                OsString::from(format!("{}:", char::from(d.to_ascii_uppercase())))
            }
            _ => p.as_os_str().to_owned(),
        },
        other => other.as_os_str().to_owned(),
    };
    let mut resolved: Vec<OsString> = Vec::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                resolved.pop();
            }
            Component::CurDir => {}
            other => resolved.push(key(other)),
        }
    }
    let root: Vec<OsString> = root.components().map(key).collect();
    resolved.starts_with(&root)
}

/// Opens a file for reading without ever blocking on it and without following a symlink in the
/// last path component. `O_NONBLOCK` makes opening a FIFO return at once instead of waiting for
/// a writer; the caller then sees it is not a regular file.
#[cfg(unix)]
fn open_regular(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt as _;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)
}

#[cfg(not(unix))]
fn open_regular(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::File::open(path)
}

/// Serves `embedded:` URLs from byte slices compiled into the program, keyed by URL path.
///
/// `EmbeddedLoader::new([("/app.css", include_bytes!("app.css") as &[u8])])` serves
/// `embedded://app/app.css`; the host part is ignored.
#[derive(Debug, Clone, Default)]
pub struct EmbeddedLoader {
    files: BTreeMap<String, &'static [u8]>,
}

impl EmbeddedLoader {
    /// Builds a loader from `(path, bytes)` pairs. Paths start with `/`.
    pub fn new<'a>(files: impl IntoIterator<Item = (&'a str, &'static [u8])>) -> Self {
        Self {
            files: files
                .into_iter()
                .map(|(path, bytes)| (path.to_owned(), bytes))
                .collect(),
        }
    }
}

impl ResourceLoader for EmbeddedLoader {
    fn load(&self, url: &ResourceUrl, max_bytes: Option<usize>) -> Result<Vec<u8>, LoadError> {
        let text = url.label();
        if url.scheme() != "embedded" {
            return Err(LoadError::UnsupportedScheme { url: text });
        }
        let bytes = self
            .files
            .get(url.path())
            .ok_or_else(|| LoadError::NotFound { url: text.clone() })?;
        check_size(&text, bytes.len() as u64, max_bytes)?;
        Ok(bytes.to_vec())
    }
}

/// Tries loaders in order, moving on only when one does not serve the scheme.
#[derive(Default)]
pub struct ChainLoader {
    loaders: Vec<Arc<dyn ResourceLoader>>,
}

impl std::fmt::Debug for ChainLoader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChainLoader")
            .field("loaders", &self.loaders.len())
            .finish()
    }
}

impl ChainLoader {
    /// An empty chain, which serves nothing.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a loader to the chain.
    #[must_use]
    pub fn with(mut self, loader: impl ResourceLoader) -> Self {
        self.loaders.push(Arc::new(loader));
        self
    }
}

impl ResourceLoader for ChainLoader {
    fn load(&self, url: &ResourceUrl, max_bytes: Option<usize>) -> Result<Vec<u8>, LoadError> {
        for loader in &self.loaders {
            match loader.load(url, max_bytes) {
                Err(LoadError::UnsupportedScheme { url: _ }) => {}
                other => return other,
            }
        }
        Err(LoadError::UnsupportedScheme {
            url: url.as_str().to_owned(),
        })
    }
}

pub(super) fn check_size(url: &str, size: u64, max_bytes: Option<usize>) -> Result<(), LoadError> {
    match max_bytes {
        Some(limit) if size > limit as u64 => Err(LoadError::TooLarge {
            url: url.to_owned(),
            size,
            limit,
        }),
        _ => Ok(()),
    }
}

/// A canonical test directory as a path a `file:` URL can hold: Windows canonicalises to the
/// verbatim `\\?\C:\` form, which `Url::from_file_path` rejects, so the prefix is dropped.
#[cfg(test)]
pub(super) fn canonical_scratch(dir: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    let path = std::fs::canonicalize(dir)?;
    let text = path.to_string_lossy();
    Ok(match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.chars().nth(1) == Some(':') => std::path::PathBuf::from(rest),
        _ => path,
    })
}

#[cfg(test)]
mod tests;
