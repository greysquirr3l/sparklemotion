//! Per-document budgets and content checks for what a document asks to load.
//!
//! Every fetch passes through [`Admission`] twice: once before a loader runs (does the
//! document still have request budget, is this `@import` too deep) and once with the bytes the
//! loader returned (is this image too big, is this font too large, is this stylesheet a
//! selector bomb). Nothing here decodes an image or parses a font; the checks read headers and
//! scan text, so a refused resource costs the bytes already loaded and no more.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use blitz_traits::net::Url;

use crate::adapters::secondary::css_shim::{ShimEnvironment, ShimError, shim_stylesheet};

use super::css_scan::scan_css;
use super::edit::apply;
use super::html_scan::scan_html;
use super::limits::{Exceeded, LimitKind, Limits, widen};
use super::loader::{LoadError, shorten};
use super::selector_work::WorkTally;
use super::shim::{SharedLog, sheet_limits};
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
    /// The selector weight of the document, which a stylesheet a loader returns adds to.
    work: Arc<WorkTally>,
    /// The CSS shim's environment when the document was created, and where its reports go.
    /// A loaded stylesheet is shimmed once, with the media features of that moment.
    shim: Option<(ShimEnvironment, SharedLog)>,
}

impl Admission {
    pub(super) fn new(
        limits: Limits,
        work: Arc<WorkTally>,
        shim: Option<(ShimEnvironment, SharedLog)>,
    ) -> Self {
        Self {
            limits,
            budget: Mutex::default(),
            work,
            shim,
        }
    }

    /// The stylesheet as the CSS shim rewrites it, or `None` when it has nothing to rewrite or
    /// the document reads CSS raw.
    fn shim(&self, url: &Url, css: &str) -> Result<Option<String>, LoadError> {
        let Some((env, log)) = &self.shim else {
            return Ok(None);
        };
        let out = shim_stylesheet(css, *env, &sheet_limits(&self.limits)).map_err(|e| {
            let ShimError::InputTooLarge { observed, max } = e;
            LoadError::exceeded(
                url.as_str(),
                Exceeded {
                    limit: LimitKind::StylesheetBytes,
                    observed: widen(observed),
                    max: widen(max),
                },
            )
        })?;
        log.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .record(&out);
        Ok((out.rewrites > 0).then_some(out.css))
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

    /// The check on the bytes a loader returned. The bytes that come back are the ones to hand
    /// to Blitz: for a stylesheet or a page, anything Blitz would panic on is cut out first.
    pub(super) fn admit_bytes(&self, url: &Url, bytes: Vec<u8>) -> Result<Admitted, LoadError> {
        let fail = |e| LoadError::exceeded(url.as_str(), e);
        {
            let mut budget = self.budget();
            budget.bytes = budget.bytes.saturating_add(widen(bytes.len()));
            self.limits
                .check(LimitKind::TotalResourceBytes, budget.bytes)
                .map_err(fail)?;
        }
        match classify(&bytes) {
            Kind::Image(dims) => self
                .admit_image(url, dims)
                .map(|()| Admitted::unchanged(bytes)),
            Kind::Font { declared } => {
                self.limits
                    .check(LimitKind::FontBytes, widen(bytes.len()))
                    .and_then(|()| {
                        declared
                            .map_or(Ok(()), |size| self.limits.check(LimitKind::FontBytes, size))
                    })
                    .map_err(fail)?;
                if font_header_is_sound(&bytes) {
                    Ok(Admitted::unchanged(bytes))
                } else {
                    Err(LoadError::Undecodable {
                        url: shorten(url.as_str()),
                        what: "font",
                    })
                }
            }
            Kind::Html => {
                let text = String::from_utf8_lossy(&bytes);
                let report = scan_html(&text, &self.limits, url).map_err(fail)?;
                let refused = report.refused;
                if report.edits.is_empty() {
                    Ok(Admitted { bytes, refused })
                } else {
                    let bytes = apply(&text, &report.edits).into_bytes();
                    Ok(Admitted { bytes, refused })
                }
            }
            // Blitz cannot draw SVG (its support reads local files, so it is compiled out):
            // Sparklemotion parses it with options that read none and hands Blitz a PNG. SVG that does
            // not parse goes on unchanged and fails to decode, which is reported.
            Kind::Svg => super::svg::transcode(&bytes).map_or_else(
                || Ok(Admitted::unchanged(bytes)),
                |png| {
                    let dims = match classify(&png) {
                        Kind::Image(dims) => dims,
                        _ => None,
                    };
                    self.admit_image(url, dims)
                        .map(|()| Admitted::unchanged(png))
                },
            ),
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

    /// Text that is not an image, font, or markup is read as a stylesheet when it is UTF-8
    /// (Blitz drops a stylesheet that is not).
    fn admit_text(&self, url: &Url, bytes: Vec<u8>) -> Result<Admitted, LoadError> {
        let Ok(text) = std::str::from_utf8(&bytes) else {
            return Ok(Admitted::unchanged(bytes));
        };
        let shimmed = self.shim(url, text)?;
        let rewritten = shimmed.is_some();
        let css = shimmed.as_deref().unwrap_or(text);
        let report =
            scan_css(css, &self.limits, url).map_err(|e| LoadError::exceeded(url.as_str(), e))?;
        // A sheet that would put the document's estimated cascade work over the limit is
        // refused like any other over-limit resource: it reaches Blitz as an empty sheet.
        self.work
            .try_add(&report.selector_work, &self.limits)
            .map_err(|e| LoadError::exceeded(url.as_str(), e))?;
        let mut budget = self.budget();
        let depth = budget.import_depth.get(url.as_str()).copied().unwrap_or(0) + 1;
        for target in &report.imports {
            if budget.import_depth.len() >= MAX_TRACKED_IMPORTS {
                break;
            }
            if let Ok(resolved) = url.join(target) {
                let slot = budget
                    .import_depth
                    .entry(resolved.as_str().to_owned())
                    .or_insert(0);
                *slot = (*slot).max(depth);
            }
        }
        drop(budget);
        let refused = report
            .refused
            .iter()
            .map(|target| LoadError::Unresolvable {
                url: shorten(target),
            })
            .collect();
        if !report.edits.is_empty() {
            let bytes = apply(css, &report.edits).into_bytes();
            Ok(Admitted { bytes, refused })
        } else if rewritten {
            Ok(Admitted {
                bytes: css.as_bytes().to_vec(),
                refused,
            })
        } else {
            Ok(Admitted { bytes, refused })
        }
    }
}

/// Bytes cleared to go to Blitz, and what was cut out of them on the way.
#[derive(Debug)]
pub(super) struct Admitted {
    pub(super) bytes: Vec<u8>,
    /// One error for each value that was cut out.
    pub(super) refused: Vec<LoadError>,
}

impl Admitted {
    const fn unchanged(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            refused: Vec::new(),
        }
    }
}
