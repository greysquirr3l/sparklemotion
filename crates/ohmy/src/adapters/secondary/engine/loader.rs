//! Resource loading for stylesheets, images, and fonts the document refers to.
//!
//! The caller supplies a [`ResourceLoader`]. Two are provided: [`FileLoader`], which serves
//! only files under one canonicalised directory, and [`EmbeddedLoader`], which serves bytes
//! compiled into the program. There is no network loader: `http` and `https` URLs fail with
//! [`LoadError::NetworkDisabled`] before any loader sees them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request, Url};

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
    /// The path resolves outside the directory the file loader is confined to.
    #[error("{} is outside the allowed directory {}", path.display(), root.display())]
    OutsideRoot {
        /// The canonicalised path that was requested.
        path: PathBuf,
        /// The canonicalised allowed directory.
        root: PathBuf,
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

/// A parsed absolute URL a loader is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceUrl(Url);

impl ResourceUrl {
    /// Parses an absolute URL.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::InvalidPath`] when the text is not an absolute URL.
    pub fn parse(text: &str) -> Result<Self, LoadError> {
        Url::parse(text)
            .map(Self)
            .map_err(|_| LoadError::InvalidPath {
                url: text.to_owned(),
            })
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
/// use ohmy::adapters::secondary::engine::{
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
        let text = url.as_str().to_owned();
        if url.scheme() != "file" {
            return Err(LoadError::UnsupportedScheme { url: text });
        }
        let requested = url
            .0
            .to_file_path()
            .map_err(|()| LoadError::InvalidPath { url: text.clone() })?;
        let path = std::fs::canonicalize(&requested).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => LoadError::NotFound { url: text.clone() },
            kind => LoadError::Io {
                url: text.clone(),
                kind,
            },
        })?;
        if !path.starts_with(&self.root) {
            return Err(LoadError::OutsideRoot {
                path,
                root: self.root.clone(),
            });
        }
        let io = |e: std::io::Error| LoadError::Io {
            url: text.clone(),
            kind: e.kind(),
        };
        let size = std::fs::metadata(&path).map_err(io)?.len();
        check_size(&text, size, max_bytes)?;
        std::fs::read(&path).map_err(io)
    }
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
        let text = url.as_str().to_owned();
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
                Err(LoadError::UnsupportedScheme { .. }) => {}
                other => return other,
            }
        }
        Err(LoadError::UnsupportedScheme {
            url: url.as_str().to_owned(),
        })
    }
}

fn check_size(url: &str, size: u64, max_bytes: Option<usize>) -> Result<(), LoadError> {
    match max_bytes {
        Some(limit) if size > limit as u64 => Err(LoadError::TooLarge {
            url: url.to_owned(),
            size,
            limit,
        }),
        _ => Ok(()),
    }
}

/// How many failures one document keeps between calls to `take_resource_errors`. A hostile
/// document with thousands of `<img>` tags would otherwise grow the list without bound. The
/// final untrusted-content limits belong to T07; this is the seam it tunes.
pub(super) const MAX_RECORDED_ERRORS: usize = 256;

/// The failures kept so far and how many more were dropped for lack of room.
#[derive(Debug, Default)]
pub(super) struct ErrorLog {
    errors: Vec<LoadError>,
    dropped: usize,
}

impl ErrorLog {
    fn push(&mut self, error: LoadError) {
        if self.errors.len() < MAX_RECORDED_ERRORS {
            self.errors.push(error);
        } else {
            self.dropped = self.dropped.saturating_add(1);
        }
    }

    /// Empties the log. A non-zero drop count ends the list with [`LoadError::Overflow`], so
    /// the loss is visible to the caller.
    pub(super) fn take(&mut self) -> Vec<LoadError> {
        let mut errors = std::mem::take(&mut self.errors);
        let dropped = std::mem::take(&mut self.dropped);
        if dropped > 0 {
            errors.push(LoadError::Overflow { dropped });
        }
        errors
    }
}

/// Failures recorded while the engine asked for resources during parse and resolve, where
/// there is no caller to return them to.
pub(super) type ErrorSink = Arc<Mutex<ErrorLog>>;

/// Adapts a [`ResourceLoader`] to Blitz's fetch interface.
pub(super) struct LoaderNetProvider {
    loader: Option<Arc<dyn ResourceLoader>>,
    max_bytes: Option<usize>,
    errors: ErrorSink,
}

impl LoaderNetProvider {
    pub(super) fn new(
        loader: Option<Arc<dyn ResourceLoader>>,
        max_bytes: Option<usize>,
        errors: ErrorSink,
    ) -> Self {
        Self {
            loader,
            max_bytes,
            errors,
        }
    }

    fn record(&self, error: LoadError) {
        self.errors
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(error);
    }

    fn load(&self, url: &Url) -> Result<Vec<u8>, LoadError> {
        let text = url.as_str().to_owned();
        if matches!(url.scheme(), "http" | "https" | "ftp" | "ws" | "wss") {
            return Err(LoadError::NetworkDisabled { url: text });
        }
        let loader = self
            .loader
            .as_ref()
            .ok_or_else(|| LoadError::NoLoader { url: text.clone() })?;
        let bytes = loader.load(&ResourceUrl(url.clone()), self.max_bytes)?;
        check_size(&text, bytes.len() as u64, self.max_bytes)?;
        Ok(bytes)
    }
}

impl NetProvider for LoaderNetProvider {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        let url = request.url.to_string();
        match self.load(&request.url) {
            Ok(bytes) => handler.bytes(url, Bytes::from(bytes)),
            Err(error) => {
                self.record(error);
                // Blitz holds rendering back until every critical resource answers, so a
                // failed one still answers, with no bytes: an empty stylesheet, an image that
                // fails to decode. The typed error is kept for the caller.
                handler.bytes(url, Bytes::new());
            }
        }
    }

    fn is_noop(&self) -> bool {
        self.loader.is_none()
    }
}

#[cfg(test)]
mod tests;
