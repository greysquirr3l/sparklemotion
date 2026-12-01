//! Per-document budgets and content checks for what a document asks to load.
//!
//! Every fetch passes through [`Admission`] twice: once before a loader runs (does the
//! document still have request budget, is this `@import` too deep) and once with the bytes the
//! loader returned (is this image too big, is this font too large, is this stylesheet a
//! selector bomb). Nothing here decodes an image or parses a font; the checks read headers and
//! scan text, so a refused resource costs the bytes already loaded and no more.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use blitz_traits::net::Url;

use super::css_scan::scan_css;
use super::html_scan::scan_html;
use super::limits::{LimitKind, Limits, widen};
use super::loader::{LoadError, shorten};
use super::sniff::{Kind, classify, font_header_is_sound};

/// How many `@import` targets are remembered across a document. Past this, imports are no
/// longer tracked and only Blitz's own depth limit of 16 applies.
const MAX_TRACKED_IMPORTS: usize = 4096;

#[derive(Debug, Default)]
struct Budget {
    requests: usize,
    bytes: u64,
    pixels: u64,
    /// Import depth of each stylesheet URL that an earlier stylesheet imported. A stylesheet
    /// not in the map was linked from the document, at depth 0.
    import_depth: BTreeMap<String, usize>,
}

/// The limits and what one document has spent of them.
#[derive(Debug)]
pub(super) struct Admission {
    limits: Limits,
    budget: Mutex<Budget>,
}

impl Admission {
    pub(super) fn new(limits: Limits) -> Self {
        Self {
            limits,
            budget: Mutex::default(),
        }
    }

    pub(super) const fn limits(&self) -> &Limits {
        &self.limits
    }

    fn budget(&self) -> std::sync::MutexGuard<'_, Budget> {
        self.budget.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The check before a loader runs. Counts the request.
    pub(super) fn admit_request(&self, url: &Url) -> Result<(), LoadError> {
        let mut budget = self.budget();
        budget.requests = budget.requests.saturating_add(1);
        let depth = budget.import_depth.get(url.as_str()).copied().unwrap_or(0);
        self.limits
            .check(LimitKind::ResourceRequests, widen(budget.requests))
            .and_then(|()| self.limits.check(LimitKind::ImportDepth, widen(depth)))
            .map_err(|e| LoadError::exceeded(url.as_str(), e))
    }

    /// The check on the bytes a loader returned.
    pub(super) fn admit_bytes(&self, url: &Url, bytes: &[u8]) -> Result<(), LoadError> {
        let fail = |e| LoadError::exceeded(url.as_str(), e);
        {
            let mut budget = self.budget();
            budget.bytes = budget.bytes.saturating_add(widen(bytes.len()));
            self.limits
                .check(LimitKind::TotalResourceBytes, budget.bytes)
                .map_err(fail)?;
        }
        match classify(bytes) {
            Kind::Image(dims) => self.admit_image(url, dims),
            Kind::Font { declared } => {
                self.limits
                    .check(LimitKind::FontBytes, widen(bytes.len()))
                    .and_then(|()| {
                        declared
                            .map_or(Ok(()), |size| self.limits.check(LimitKind::FontBytes, size))
                    })
                    .map_err(fail)?;
                if font_header_is_sound(bytes) {
                    Ok(())
                } else {
                    Err(LoadError::Undecodable {
                        url: shorten(url.as_str()),
                        what: "font",
                    })
                }
            }
            Kind::Html => scan_html(&String::from_utf8_lossy(bytes), &self.limits, url)
                .map(|_| ())
                .map_err(fail),
            Kind::Svg => Ok(()),
            Kind::Other => self.admit_text(url, bytes),
        }
    }

    fn admit_image(&self, url: &Url, dims: Option<(u64, u64)>) -> Result<(), LoadError> {
        let Some((width, height)) = dims else {
            return Ok(());
        };
        let fail = |e| LoadError::exceeded(url.as_str(), e);
        let pixels = width.saturating_mul(height);
        self.limits
            .check(LimitKind::ImagePixels, pixels)
            .map_err(fail)?;
        let mut budget = self.budget();
        budget.pixels = budget.pixels.saturating_add(pixels);
        self.limits
            .check(LimitKind::TotalImagePixels, budget.pixels)
            .map_err(fail)
    }

    /// Text that is not an image, font, or markup is read as a stylesheet when it is UTF-8.
    fn admit_text(&self, url: &Url, bytes: &[u8]) -> Result<(), LoadError> {
        let Ok(css) = std::str::from_utf8(bytes) else {
            return Ok(());
        };
        let report =
            scan_css(css, &self.limits, url).map_err(|e| LoadError::exceeded(url.as_str(), e))?;
        let mut budget = self.budget();
        let depth = budget.import_depth.get(url.as_str()).copied().unwrap_or(0) + 1;
        for target in report.imports {
            if budget.import_depth.len() >= MAX_TRACKED_IMPORTS {
                break;
            }
            if let Ok(resolved) = url.join(&target) {
                let slot = budget
                    .import_depth
                    .entry(resolved.as_str().to_owned())
                    .or_insert(0);
                *slot = (*slot).max(depth);
            }
        }
        drop(budget);
        Ok(())
    }
}
