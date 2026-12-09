//! The bridge between Blitz's fetch interface and the caller's [`ResourceLoader`].
//!
//! Blitz asks for resources while it parses and resolves, where there is no caller to hand an
//! error to. This provider answers every request: a good one with the bytes, a refused or
//! failed one with no bytes (an empty stylesheet, an image that does not decode, a font that
//! is ignored) plus a typed [`LoadError`] kept for the caller. The document then renders
//! without the resource instead of waiting for it or failing.
//!
//! Order of checks for one request: request budget and `@import` depth, scheme (script and
//! network URLs stop here), `data:` decoding, the caller's loader, then the content checks in
//! [`Admission`].

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request, Url};

use super::admission::{Admission, Admitted};
use super::data_url::{self, DataUrlError};
use super::limits::{DEFAULT_RECORDED_ERRORS, LimitKind, Limits, widen};
use super::loader::{LoadError, ResourceLoader, ResourceUrl, check_size, shorten};
use super::selector_work::WorkTally;
use super::shim::SharedLog;
use crate::adapters::secondary::css_shim::ShimEnvironment;

/// The failures kept so far and how many more were dropped for lack of room.
#[derive(Debug)]
pub(super) struct ErrorLog {
    errors: Vec<LoadError>,
    dropped: usize,
    capacity: usize,
    /// URLs whose bytes were handed to Blitz. An image on this list that still has no pixels
    /// after a resolve was rejected by the decoder, which does not say so itself.
    delivered: BTreeSet<String>,
    /// Images already reported as undecodable, so a later resolve does not report them again.
    reported: BTreeSet<String>,
}

/// URLs remembered per document; the request limit keeps the real number far below this.
const MAX_REMEMBERED_URLS: usize = 1024;

impl Default for ErrorLog {
    fn default() -> Self {
        Self::with_capacity(DEFAULT_RECORDED_ERRORS)
    }
}

impl ErrorLog {
    pub(super) const fn with_capacity(capacity: usize) -> Self {
        Self {
            errors: Vec::new(),
            dropped: 0,
            capacity,
            delivered: BTreeSet::new(),
            reported: BTreeSet::new(),
        }
    }

    fn mark_delivered(&mut self, url: &str) {
        if self.delivered.len() < MAX_REMEMBERED_URLS {
            self.delivered.insert(url.to_owned());
        }
    }

    /// True when Blitz was given bytes for `url`.
    pub(super) fn was_delivered(&self, url: &str) -> bool {
        self.delivered.contains(url)
    }

    /// Records that the decoder rejected the image at `url`, once.
    pub(super) fn note_undecodable_image(&mut self, url: &str) {
        if self.reported.len() < MAX_REMEMBERED_URLS && self.reported.insert(url.to_owned()) {
            self.push(LoadError::Undecodable {
                url: shorten(url),
                what: "image",
            });
        }
    }

    /// Records a failure once. A repeat of one already kept is ignored, so a page that uses a
    /// missing image in twenty places reports it once.
    pub(super) fn push(&mut self, error: LoadError) {
        if self.errors.contains(&error) {
            return;
        }
        if self.errors.len() < self.capacity {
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

/// The font files the provider has served, in order. Blitz registers them with its own font
/// context, which is private; the builder lays out placeholders with another (see
/// `display_list/placeholder.rs`) and registers them there too.
pub(super) type FontSink = Arc<Mutex<Vec<Arc<Vec<u8>>>>>;

/// True for the bytes of a TrueType or OpenType font or collection, by their first tag. WOFF
/// and WOFF2 files are left out: Blitz decodes them, and the copy here would need the same.
fn is_font(bytes: &[u8]) -> bool {
    matches!(
        bytes.get(..4),
        Some([0, 1, 0, 0] | b"OTTO" | b"true" | b"ttcf")
    )
}

/// Adapts a [`ResourceLoader`] to Blitz's fetch interface.
pub(super) struct LoaderNetProvider {
    loader: Option<Arc<dyn ResourceLoader>>,
    admission: Admission,
    errors: ErrorSink,
    /// Fetches answered so far. Blitz takes an answer in on its next resolve, so a count that
    /// moved since a resolve started means another resolve has work.
    fetches: Arc<AtomicU64>,
    /// The fonts served so far.
    fonts: FontSink,
}

impl LoaderNetProvider {
    /// `shim` is the CSS shim's environment and the log its reports go to, or `None` for a
    /// document that reads CSS raw.
    pub(super) fn new(
        loader: Option<Arc<dyn ResourceLoader>>,
        limits: Limits,
        errors: ErrorSink,
        work: Arc<WorkTally>,
        shim: Option<(ShimEnvironment, SharedLog)>,
        fetches: Arc<AtomicU64>,
        fonts: FontSink,
    ) -> Self {
        Self {
            loader,
            admission: Admission::new(limits, work, shim),
            errors,
            fetches,
            fonts,
        }
    }

    fn record(&self, error: LoadError) {
        self.errors
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(error);
    }

    fn load(&self, url: &Url) -> Result<Admitted, LoadError> {
        let label = shorten(url.as_str());
        self.admission.admit_request(url)?;
        let bytes = self.fetch_bytes(url, &label)?;
        let limits = self.admission.limits();
        check_size(&label, widen(bytes.len()), Some(limits.max_resource_bytes))?;
        self.admission.admit_bytes(url, bytes)
    }

    fn fetch_bytes(&self, url: &Url, label: &str) -> Result<Vec<u8>, LoadError> {
        match url.scheme() {
            "http" | "https" | "ftp" | "ws" | "wss" => Err(LoadError::NetworkDisabled {
                url: label.to_owned(),
            }),
            "data" => self.data_url(url, label),
            _ => {
                let resource = ResourceUrl::from_url(url.clone())?;
                let loader = self.loader.as_ref().ok_or_else(|| LoadError::NoLoader {
                    url: label.to_owned(),
                })?;
                loader.load(&resource, Some(self.admission.limits().max_resource_bytes))
            }
        }
    }

    fn data_url(&self, url: &Url, label: &str) -> Result<Vec<u8>, LoadError> {
        self.admission
            .limits()
            .check(LimitKind::DataUrlBytes, widen(url.as_str().len()))
            .map_err(|e| LoadError::exceeded(label, e))?;
        let after_scheme = url.as_str().split_once(':').map_or("", |(_, rest)| rest);
        data_url::decode(after_scheme).map_err(|e| match e {
            DataUrlError::NoComma | DataUrlError::BadBase64 => LoadError::InvalidPath {
                url: label.to_owned(),
            },
        })
    }
}

impl NetProvider for LoaderNetProvider {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        self.fetches.fetch_add(1, Ordering::Relaxed);
        let url = request.url.to_string();
        match self.load(&request.url) {
            Ok(Admitted { bytes, refused }) => {
                for error in refused {
                    self.record(error);
                }
                self.errors
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .mark_delivered(&url);
                if is_font(&bytes) {
                    self.fonts
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(Arc::new(bytes.clone()));
                }
                handler.bytes(url, Bytes::from(bytes));
            }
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
