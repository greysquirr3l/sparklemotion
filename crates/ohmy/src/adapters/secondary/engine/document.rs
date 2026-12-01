//! The document handle: parse HTML, add stylesheets, set the viewport and media features,
//! and resolve styles and layout.

use std::borrow::Cow;
use std::cell::Cell;
use std::sync::{Arc, Mutex, PoisonError};

use blitz_dom::{DocumentConfig, QualName, local_name, ns};
use blitz_html::HtmlDocument;
use blitz_traits::net::Url;
use blitz_traits::shell::{ColorScheme as BlitzScheme, Viewport as BlitzViewport};

use crate::domain::ids::NodeId;
use crate::domain::viewport::{ColorScheme, MediaFeatures};

use super::css_scan::scan_css;
use super::dom_check::check_tree;
use super::edit;
use super::error::EngineError;
use super::guard::contain;
use super::html_scan::scan_html;
use super::limits::{LimitKind, Limits, widen};
use super::loader::{LoadError, ResourceLoader};
use super::provider::{ErrorLog, ErrorSink, LoaderNetProvider};

/// The base URL of a document that was not given one.
const DEFAULT_BASE_URL: &str = "embedded://document/";

/// What a document is parsed with.
#[derive(Clone, Default)]
pub struct EngineOptions {
    /// The absolute URL relative references in the document resolve against.
    pub base_url: Option<String>,
    /// The viewport and media features the cascade starts with.
    pub media: MediaFeatures,
    /// Where stylesheets, images, and fonts come from. With none, every reference fails with
    /// [`LoadError::NoLoader`] instead of reaching the network.
    pub loader: Option<Arc<dyn ResourceLoader>>,
    /// Caps on input size.
    pub limits: Limits,
}

impl EngineOptions {
    /// Starts from the defaults with this base URL.
    #[must_use]
    pub fn with_base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = Some(url.into());
        self
    }

    /// Sets the viewport and media features.
    #[must_use]
    pub const fn with_media(mut self, media: MediaFeatures) -> Self {
        self.media = media;
        self
    }

    /// Sets the resource loader.
    #[must_use]
    pub fn with_loader(mut self, loader: impl ResourceLoader) -> Self {
        self.loader = Some(Arc::new(loader));
        self
    }

    /// Sets the input size caps.
    #[must_use]
    pub const fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }
}

/// A parsed document with its cascade and layout. Every operation that names a node takes a
/// [`NodeId`] and checks it first.
///
/// ```
/// # #[cfg(feature = "document")]
/// # {
/// use ohmy::adapters::secondary::engine::{EngineDocument, EngineOptions};
///
/// let mut doc = EngineDocument::from_html(
///     "<body><div id=a class=x></div></body>",
///     EngineOptions::default(),
/// )
/// .expect("parses");
/// doc.add_stylesheet("html,body{margin:0}#a{height:10px}#a.x{height:30px}")
///     .expect("adds");
/// doc.resolve(0.0);
/// let a = doc.element_by_id("a").expect("a");
/// assert_eq!(doc.rect_of(a).expect("box").size.height.0, 30.0);
///
/// doc.remove_class(a, "x").expect("removes");
/// doc.resolve(0.1);
/// assert_eq!(doc.rect_of(a).expect("box").size.height.0, 10.0);
/// # }
/// ```
pub struct EngineDocument {
    pub(super) doc: HtmlDocument,
    media: MediaFeatures,
    pub(super) errors: ErrorSink,
    pub(super) base: Url,
    pub(super) limits: Limits,
    /// Nodes in the tree: what the parse produced, plus what the mutation API added, minus what
    /// it removed. The mutation API holds this to `max_node_count`.
    pub(super) nodes: usize,
    /// The stage of the first engine panic. Once set, no call reaches the Blitz document.
    poisoned: Cell<Option<&'static str>>,
}

impl std::fmt::Debug for EngineOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineOptions")
            .field("base_url", &self.base_url)
            .field("media", &self.media)
            .field("loader", &self.loader.is_some())
            .field("limits", &self.limits)
            .finish()
    }
}

/// Parses documents with one set of options. This is what the load-document handler calls.
#[derive(Debug, Clone, Default)]
pub struct EngineParser {
    options: EngineOptions,
}

impl EngineParser {
    /// A parser that applies `options` to every document.
    #[must_use]
    pub const fn new(options: EngineOptions) -> Self {
        Self { options }
    }

    /// Parses `html`, with `base_url` overriding the one in the options when given.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidBaseUrl`] or [`EngineError::LimitExceeded`].
    pub fn parse(&self, html: &str, base_url: Option<&str>) -> Result<EngineDocument, EngineError> {
        let mut options = self.options.clone();
        if let Some(url) = base_url {
            options.base_url = Some(url.to_owned());
        }
        EngineDocument::from_html(html, options)
    }
}

/// CSS pixels to the whole device pixels Blitz sizes its window in.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a viewport side is finite and positive, and the value is clamped to 2^24 first"
)]
fn device_pixels(css: f32, scale: f32) -> u32 {
    (css * scale).round().clamp(1.0, 16_777_216.0) as u32
}

fn blitz_viewport(media: &MediaFeatures) -> BlitzViewport {
    let v = media.viewport;
    let scale = v.scale().get();
    BlitzViewport::new(
        device_pixels(v.width().get(), scale),
        device_pixels(v.height().get(), scale),
        scale,
        match media.color_scheme {
            ColorScheme::Light => BlitzScheme::Light,
            ColorScheme::Dark => BlitzScheme::Dark,
        },
    )
}

impl EngineDocument {
    /// Parses an HTML document and lays out nothing yet; call [`resolve`](Self::resolve).
    ///
    /// The source is measured against the document limits before Blitz sees it (size, a
    /// cheap tag pass for node count, nesting and attributes) and the finished tree is
    /// measured again exactly. A document over any limit returns
    /// [`EngineError::LimitExceeded`] naming it, and nothing is kept.
    ///
    /// A URL in the source that does not resolve against the base (`<img src="http://[">`), and
    /// an `@import` with no usable target, are cut out before Blitz sees them. The rest of the
    /// document loads, and each cut is reported by
    /// [`take_resource_errors`](Self::take_resource_errors) as a [`LoadError::Unresolvable`].
    /// An SVG image or inline `<svg>` is not drawn: SVG support is compiled out (see
    /// `docs/security.md`).
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidBaseUrl`] for a base URL that is not absolute or cannot
    /// be a base (`data:`, `javascript:`, `mailto:`), [`EngineError::LimitExceeded`] when the
    /// document crosses a limit, and [`EngineError::EnginePanic`] when the engine panicked
    /// while parsing. Nothing is kept after an error.
    pub fn from_html(html: &str, options: EngineOptions) -> Result<Self, EngineError> {
        super::prefs::apply();
        let limits = options.limits;
        limits.check_text(html.len())?;
        // Blitz panics on a relative reference when the base cannot be a base, and on a relative
        // `@import` when there is no base at all, so there is always a usable one. A document
        // without its own resolves references against `embedded://document/`, which reaches
        // only the host's loader.
        let base_text = options.base_url.as_deref().unwrap_or(DEFAULT_BASE_URL);
        let base = Url::parse(base_text)
            .ok()
            .filter(|url| !url.cannot_be_a_base())
            .ok_or_else(|| EngineError::InvalidBaseUrl {
                url: base_text.to_owned(),
            })?;
        let report = scan_html(html, &limits, &base)?;
        let source = if report.edits.is_empty() {
            Cow::Borrowed(html)
        } else {
            Cow::Owned(edit::apply(html, &report.edits))
        };
        let errors: ErrorSink = Arc::new(Mutex::new(ErrorLog::with_capacity(
            limits.max_recorded_errors,
        )));
        for refused in report.refused {
            errors
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(refused);
        }
        let provider = LoaderNetProvider::new(options.loader, limits, Arc::clone(&errors));
        let config = DocumentConfig {
            viewport: Some(blitz_viewport(&options.media)),
            base_url: Some(String::from(base.clone())),
            net_provider: Some(Arc::new(provider)),
            ..DocumentConfig::default()
        };
        let (doc, nodes) = contain("parse", || {
            let doc = HtmlDocument::from_html(&source, config);
            check_tree(&doc, &limits).map(|nodes| (doc, nodes))
        })??;
        Ok(Self {
            doc,
            media: options.media,
            errors,
            base,
            limits,
            nodes,
            poisoned: Cell::new(None),
        })
    }

    /// Runs `f` on the Blitz document, or returns [`EngineError::Poisoned`] when an earlier call
    /// panicked. A panic inside `f` is returned as [`EngineError::EnginePanic`] and poisons the
    /// document.
    pub(super) fn guard<T>(
        &self,
        stage: &'static str,
        f: impl FnOnce(&HtmlDocument) -> T,
    ) -> Result<T, EngineError> {
        self.check_alive()?;
        contain(stage, || f(&self.doc)).inspect_err(|e| self.note_panic(e, stage))
    }

    /// [`guard`](Self::guard) for a call that changes the document.
    pub(super) fn guard_mut<T>(
        &mut self,
        stage: &'static str,
        f: impl FnOnce(&mut HtmlDocument) -> T,
    ) -> Result<T, EngineError> {
        self.check_alive()?;
        let result = contain(stage, || f(&mut self.doc));
        if let Err(e) = &result {
            self.note_panic(e, stage);
        }
        result
    }

    /// [`EngineError::Poisoned`] if an earlier call panicked.
    pub(super) const fn check_alive(&self) -> Result<(), EngineError> {
        if let Some(stage) = self.poisoned.get() {
            Err(EngineError::Poisoned { stage })
        } else {
            Ok(())
        }
    }

    fn note_panic(&self, error: &EngineError, stage: &'static str) {
        if matches!(error, EngineError::EnginePanic { .. }) && self.poisoned.get().is_none() {
            self.poisoned.set(Some(stage));
        }
    }

    /// True once an engine call has panicked. Every call after that returns
    /// [`EngineError::Poisoned`] (or, for the lookups that cannot fail, an empty answer) and
    /// never touches the Blitz document. Drop the document and parse again.
    #[must_use]
    pub const fn is_poisoned(&self) -> bool {
        self.poisoned.get().is_some()
    }

    /// Measures stylesheet text against the CSS limits and cuts out the `@import` rules Blitz
    /// would panic on, reporting each. This is the one gate for every stylesheet the caller
    /// hands in.
    pub(super) fn checked_css<'a>(&self, css: &'a str) -> Result<Cow<'a, str>, EngineError> {
        let report = scan_css(css, &self.limits, &self.base)?;
        if !report.refused.is_empty() {
            let mut log = self.errors.lock().unwrap_or_else(PoisonError::into_inner);
            for target in &report.refused {
                log.push(LoadError::Unresolvable {
                    url: super::loader::shorten(target),
                });
            }
        }
        Ok(if report.edits.is_empty() {
            Cow::Borrowed(css)
        } else {
            Cow::Owned(edit::apply(css, &report.edits))
        })
    }

    /// Adds an author stylesheet after the ones the document already has and returns the
    /// `<style>` element that holds it.
    ///
    /// An `@import` with no usable target is cut out and reported through
    /// [`take_resource_errors`](Self::take_resource_errors).
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::LimitExceeded`] when `css` crosses a stylesheet limit (its
    /// size, its block nesting or count, or the token count of one selector) or the document
    /// is at its node limit, and [`EngineError::EnginePanic`] when the engine panicked.
    pub fn add_stylesheet(&mut self, css: &str) -> Result<NodeId, EngineError> {
        self.check_alive()?;
        let css = self.checked_css(css)?;
        // The style element and its text node.
        self.limits
            .check(LimitKind::NodeCount, widen(self.nodes.saturating_add(2)))?;
        let id = self.guard_mut("add_stylesheet", |doc| {
            let host = doc
                .find_head_node()
                .map(|n| n.id)
                .or_else(|| doc.try_root_element().map(|n| n.id))
                .unwrap_or_else(|| doc.root_node().id);
            let mut edit = doc.mutate();
            let style = edit.create_element(
                QualName::new(None, ns!(html), local_name!("style")),
                Vec::new(),
            );
            let text = edit.create_text_node(&css);
            edit.append_children(style, &[text]);
            edit.append_children(host, &[style]);
            NodeId(style.as_u64())
        })?;
        self.nodes = self.nodes.saturating_add(2);
        Ok(id)
    }

    /// Sets the viewport, resolution, colour scheme, and motion preference the cascade sees.
    ///
    /// `prefers-reduced-motion` is stored but cannot reach Stylo: the engine has no such
    /// media feature (see `docs/css-support-matrix.md`), so the host must apply it itself.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::EnginePanic`] or [`EngineError::Poisoned`].
    pub fn set_media(&mut self, media: MediaFeatures) -> Result<(), EngineError> {
        self.guard_mut("set_media", |doc| doc.set_viewport(blitz_viewport(&media)))?;
        self.media = media;
        Ok(())
    }

    /// The media features last set.
    #[must_use]
    pub const fn media(&self) -> MediaFeatures {
        self.media
    }

    /// Runs the cascade and layout. `now_seconds` is the caller's animation clock; the engine
    /// never reads a clock of its own.
    ///
    /// Cascade and layout run on the calling thread and are not interruptible: a document
    /// within the limits can still cost seconds. See `docs/security.md` for measured times.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::EnginePanic`] when the engine panicked (the document is then
    /// poisoned) and [`EngineError::Poisoned`] on a document that already is.
    pub fn resolve(&mut self, now_seconds: f64) -> Result<(), EngineError> {
        self.guard_mut("resolve", |doc| doc.resolve(now_seconds))?;
        self.report_undecoded_images();
        Ok(())
    }

    /// Forces pending style changes through the cascade at `now_seconds`. Call it between
    /// removing and re-adding a class to make the animation restart: edits made without a
    /// flush in between are folded into one restyle that sees no change.
    ///
    /// # Errors
    ///
    /// The same as [`resolve`](Self::resolve).
    pub fn flush_styles(&mut self, now_seconds: f64) -> Result<(), EngineError> {
        self.guard_mut("flush_styles", |doc| doc.resolve(now_seconds))
    }

    /// True while an animation or transition needs another resolve. False on a poisoned
    /// document.
    #[must_use]
    pub fn is_animating(&self) -> bool {
        self.guard("is_animating", |doc| doc.is_animating())
            .unwrap_or(false)
    }

    /// The limits this document was parsed under.
    #[must_use]
    pub const fn limits(&self) -> Limits {
        self.limits
    }

    /// The root `<html>` element, if the document has one.
    #[must_use]
    pub fn root(&self) -> Option<NodeId> {
        self.guard("root", |doc| {
            doc.try_root_element().map(|n| NodeId(n.id.as_u64()))
        })
        .ok()
        .flatten()
    }

    /// Takes the resource failures recorded since the last call. The engine asks for
    /// resources while parsing and resolving, where there is no caller to return an error to.
    /// This is the document's error log, for the UI layer to show: each failure is a typed
    /// [`LoadError`] naming the URL and, for a limit, the limit. A failure repeated for the same
    /// URL is kept once. At most `Limits::max_recorded_errors` (256 by default) are kept; when a
    /// document produced more, the list ends with a
    /// [`LoadError::Overflow`] that counts the rest.
    #[must_use]
    pub fn take_resource_errors(&self) -> Vec<LoadError> {
        self.errors
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

impl std::fmt::Debug for EngineDocument {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineDocument")
            .field("media", &self.media)
            .finish_non_exhaustive()
    }
}
