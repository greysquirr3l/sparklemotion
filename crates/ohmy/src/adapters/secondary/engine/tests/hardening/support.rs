//! Helpers shared by the hardening tests.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use blitz_traits::net::Url;

use crate::adapters::secondary::engine::{
    EngineDocument, EngineError, EngineOptions, LimitKind, Limits, LoadError, ResourceLoader,
    ResourceUrl,
};

/// The base URL the scans resolve relative references against.
pub(super) fn base() -> Url {
    Url::parse("embedded://app/index.html").expect("a base URL")
}

/// Serves bytes by URL path and counts how often it was asked.
#[derive(Clone, Default)]
pub(super) struct MapLoader {
    files: Arc<BTreeMap<String, Vec<u8>>>,
    calls: Arc<AtomicUsize>,
}

impl MapLoader {
    pub(super) fn new<S: Into<String>>(files: impl IntoIterator<Item = (S, Vec<u8>)>) -> Self {
        Self {
            files: Arc::new(
                files
                    .into_iter()
                    .map(|(path, bytes)| (path.into(), bytes))
                    .collect(),
            ),
            calls: Arc::default(),
        }
    }

    pub(super) fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl ResourceLoader for MapLoader {
    fn load(&self, url: &ResourceUrl, _max_bytes: Option<usize>) -> Result<Vec<u8>, LoadError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.files
            .get(url.path())
            .cloned()
            .ok_or_else(|| LoadError::NotFound {
                url: url.as_str().to_owned(),
            })
    }
}

/// Options with a base URL and the loader, so relative references resolve to `/name`.
pub(super) fn options(loader: &MapLoader, limits: Limits) -> EngineOptions {
    EngineOptions::default()
        .with_base_url("embedded://app/index.html")
        .with_loader(loader.clone())
        .with_limits(limits)
}

/// The limit a parse failed on, `None` if it parsed, and a panic message for any other error.
pub(super) fn tripped(html: &str, limits: Limits) -> Option<LimitKind> {
    match EngineDocument::from_html(html, EngineOptions::default().with_limits(limits)) {
        Ok(_) => None,
        Err(EngineError::LimitExceeded {
            limit,
            observed: _,
            max: _,
        }) => Some(limit),
        Err(other) => panic!("unexpected error: {other}"),
    }
}

/// The limits that tripped while a document loaded its resources.
pub(super) fn load_trips(doc: &EngineDocument) -> Vec<LimitKind> {
    doc.take_resource_errors()
        .into_iter()
        .filter_map(|e| match e {
            LoadError::LimitExceeded {
                limit,
                url: _,
                observed: _,
                max: _,
            } => Some(limit),
            LoadError::TooLarge {
                url: _,
                size: _,
                limit: _,
            } => Some(LimitKind::ResourceBytes),
            _ => None,
        })
        .collect()
}

/// A PNG signature and header for a `width` by `height` image. It does not decode; the
/// loader's header check is what is under test.
pub(super) fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    bytes
}

/// A TrueType-flavoured file of `len` bytes that no font parser accepts.
pub(super) fn fake_font(len: usize) -> Vec<u8> {
    let mut bytes = vec![0, 1, 0, 0];
    bytes.resize(len, 0xAA);
    bytes
}

/// A one-line stylesheet padded with spaces to exactly `len` bytes.
pub(super) fn padded_css(len: usize) -> String {
    let mut css = String::from("a{}");
    while css.len() < len {
        css.push(' ');
    }
    css
}

/// `f(0)`, `f(1)`, ... for `count` items, concatenated.
pub(super) fn each(count: usize, f: impl Fn(usize) -> String) -> String {
    (0..count).fold(String::new(), |mut out, i| {
        out.push_str(&f(i));
        out
    })
}
