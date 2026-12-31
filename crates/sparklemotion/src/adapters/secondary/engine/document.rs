//! The document handle: parse HTML, add stylesheets, set the viewport and media features,
//! and resolve styles and layout.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use blitz_dom::{DocumentConfig, QualName, local_name, ns};
use blitz_html::HtmlDocument;
use blitz_traits::net::Url;
use blitz_traits::shell::{ColorScheme as BlitzScheme, Viewport as BlitzViewport};

use crate::adapters::secondary::css_shim::Capabilities;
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
#[cfg(feature = "quirks-mode")]
use super::quirks::{self, QuirksMode};
use super::selector_work::{SelectorWork, WorkTally};
use super::shim::{LoadedSheetLog, ShimState, user_agent_sheets};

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
    /// What Sparklemotion implements, for the CSS shim to answer `@supports` from. The default is what
    /// Sparklemotion implements today.
    pub capabilities: Capabilities,
    /// Hands author CSS to the engine as written, without the CSS shim. For diagnostics and the
    /// support matrix only: such a document answers `@supports` true for features that do not
    /// work, and never matches `:focus-within` or `:focus-visible`.
    pub raw_css: bool,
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

    /// Sets the capability table the CSS shim answers `@supports` from.
    #[must_use]
    pub const fn with_capabilities(mut self, capabilities: Capabilities) -> Self {
        self.capabilities = capabilities;
        self
    }

    /// Turns the CSS shim off (see [`raw_css`](Self::raw_css)).
    #[must_use]
    pub const fn with_raw_css(mut self) -> Self {
        self.raw_css = true;
        self
    }
}

/// Stylesheet text that passed the CSS limits, with the clamps and cuts applied.
pub(super) struct CheckedCss<'a> {
    pub(super) text: Cow<'a, str>,
    /// The cascade work of its selectors, by shape (see `selector_work`).
    pub(super) work: SelectorWork,
}

/// A parsed document with its cascade and layout. Every operation that names a node takes a
/// [`NodeId`] and checks it first.
///
/// ```
/// # #[cfg(feature = "document")]
/// # {
/// use sparklemotion::adapters::secondary::engine::{EngineDocument, EngineOptions};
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
    /// The rendering mode the document's doctype puts it in (see `quirks`).
    #[cfg(feature = "quirks-mode")]
    quirks_mode: QuirksMode,
    media: MediaFeatures,
    pub(super) errors: ErrorSink,
    pub(super) base: Url,
    pub(super) limits: Limits,
    /// Nodes in the tree: what the parse produced, plus what the mutation API added, minus what
    /// it removed. The mutation API holds this to `max_node_count`.
    pub(super) nodes: usize,
    /// The estimated cascade work of the selectors the document holds (see `selector_work`),
    /// shared with the provider that answers its fetches.
    pub(super) work: Arc<WorkTally>,
    /// The stage of the first engine panic. Once set, no call reaches the Blitz document.
    poisoned: Cell<Option<&'static str>>,
    /// The tree changed since the last resolve, so a geometry query would reach Blitz with a
    /// layout that no longer matches it.
    layout_stale: Cell<bool>,
    /// The tree, a class or an id changed since the elements were last counted for `work`.
    pub(super) names_stale: Cell<bool>,
    /// A resolve has completed at least once. Geometry queries on a fresh document answer with
    /// empty boxes, but a display list built from it would be an empty list that looks valid.
    resolved: Cell<bool>,
    /// What the last resolve and the last display list build cost, for a profile that says
    /// which layer of a frame was slow. See [`EngineDocument::take_layer_cost`].
    pub(super) layer_cost: Cell<crate::domain::frame_cost::LayerCost>,
    /// Copies of the fonts and images the display list builder has read (see `display_list`).
    pub(super) blobs: RefCell<super::display_list::BlobCache>,
    /// The CSS shim's state, or `None` for a document that reads CSS raw (see `shim`).
    pub(super) shim: Option<ShimState>,
    /// The values of the password fields, whose editors hold only their masks (see `password`).
    pub(super) secrets: super::password::Secrets,
    /// Fetches the provider has answered.
    fetches: Arc<AtomicU64>,
    /// The fetch count when the last resolve started: answers up to it are taken in.
    drained: Cell<u64>,
    /// The inline `<svg>` elements Sparklemotion parsed, and their drawings (see `svg`).
    pub(super) svgs: super::svg::SvgStore,
    /// The font and layout contexts placeholders are laid out with; the font context shares
    /// its collection with Blitz's.
    pub(super) placeholders: super::display_list::Placeholders,
    /// The font context the fonts of the document are looked up in. It shares its collection
    /// with Blitz's, so a font an `@font-face` rule brings in is found here as well.
    pub(super) font_ctx: RefCell<parley::FontContext>,
    /// The line height the engine gave each text control, so an unchanged one is not written
    /// again (the declaration does not read back from the `style` attribute).
    pub(super) line_heights: RefCell<BTreeMap<NodeId, String>>,
    /// The width the engine gave each text control, so an unchanged one is not written again
    /// (the declaration does not read back from the `style` attribute).
    pub(super) widths: RefCell<BTreeMap<NodeId, f32>>,
    /// The vertical alignment the engine gave each text control, so an unchanged one is not
    /// written again (the declaration does not read back from the `style` attribute).
    pub(super) baseline_aligns: RefCell<BTreeMap<NodeId, String>>,
    /// The colour of the body the engine wrote to the root element for the quirks-mode rule
    /// that gives a table the colour of the body (see `quirks`).
    #[cfg(feature = "quirks-mode")]
    pub(super) body_colour: RefCell<Option<String>>,
    /// The sizes slot views reported (see `slots`).
    pub(super) slots: super::slots::SlotSizes,
    /// Open popovers and modal dialogs (see `top_layer`).
    pub(super) top_layer: super::top_layer::TopLayer,
    /// What anchor positioning wrote (see `anchors`).
    pub(super) anchored: super::anchors::Anchored,
}

impl std::fmt::Debug for EngineOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineOptions")
            .field("base_url", &self.base_url)
            .field("media", &self.media)
            .field("loader", &self.loader.is_some())
            .field("limits", &self.limits)
            .field("capabilities", &self.capabilities)
            .field("raw_css", &self.raw_css)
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

/// The mode Blitz lays the document out by.
#[cfg(feature = "quirks-mode")]
const fn blitz_quirks_mode(mode: QuirksMode) -> blitz_dom::QuirksMode {
    match mode {
        QuirksMode::NoQuirks => blitz_dom::QuirksMode::NoQuirks,
        QuirksMode::LimitedQuirks => blitz_dom::QuirksMode::LimitedQuirks,
        QuirksMode::Quirks => blitz_dom::QuirksMode::Quirks,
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

/// Marks every element for Blitz to recompute its scrollable overflow and transform. Blitz keeps
/// both in device pixels and recomputes them only for damaged nodes, and a scale change alone
/// damages none, so after a move to a display of another scale they would stay at the old one:
/// a short document would scroll, and a rotated box would be placed for the old scale.
fn recalculate_overflow(doc: &mut HtmlDocument) {
    use style::selector_parser::RestyleDamage;

    let mut ids = Vec::new();
    let mut stack = vec![doc.root_node().id];
    while let Some(id) = stack.pop() {
        let Some(node) = doc.get_node(id) else {
            continue;
        };
        ids.push(id);
        stack.extend(node.children.iter().copied());
    }
    for id in ids {
        if let Some(node) = doc.get_node_mut(id) {
            node.insert_damage(RestyleDamage::RECALCULATE_OVERFLOW);
        }
    }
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
    /// A number too large for float layout in CSS (`padding:1e38px`) or in an HTML length
    /// attribute (`<table width=40000000>`) is clamped in place, keeping its sign and unit. SVG
    /// (an SVG image or an inline `<svg>`) is drawn by Sparklemotion with options that read no file, not
    /// by Blitz (see `docs/security.md`).
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidBaseUrl`] for a base URL that is not absolute or cannot
    /// be a base (`data:`, `javascript:`, `mailto:`), [`EngineError::LimitExceeded`] when the
    /// document crosses a limit (including [`LimitKind::SelectorWork`](super::LimitKind), the
    /// estimate of cascade cost), and [`EngineError::EnginePanic`] when the engine panicked
    /// while parsing. Nothing is kept after an error.
    #[expect(
        clippy::too_many_lines,
        reason = "the construction is one sequence of steps from the source text to the document, and each step names what it does"
    )]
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
        // The doctype decides the rendering mode the document is laid out by.
        #[cfg(feature = "quirks-mode")]
        let quirks_mode = quirks::detect(&source);
        // A quirks-mode document reads its values as Chrome reads them in quirks mode.
        #[cfg(feature = "quirks-mode")]
        let quirks = quirks_mode == QuirksMode::Quirks;
        #[cfg(not(feature = "quirks-mode"))]
        let quirks = false;
        let work = Arc::new(WorkTally::default());
        work.add(&report.selector_work);
        let errors: ErrorSink = Arc::new(Mutex::new(ErrorLog::with_capacity(
            limits.max_recorded_errors,
        )));
        for refused in report.refused {
            errors
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(refused);
        }
        let loaded = Arc::new(Mutex::new(LoadedSheetLog::default()));
        let fetches = Arc::new(AtomicU64::new(0));
        let shim = (!options.raw_css).then(|| {
            ShimState::new(
                options.capabilities,
                options.media,
                quirks,
                Arc::clone(&loaded),
            )
        });
        let provider = LoaderNetProvider::new(
            options.loader,
            limits,
            Arc::clone(&errors),
            Arc::clone(&work),
            shim.as_ref().map(|s| (s.env(), loaded)),
            Arc::clone(&fetches),
        );
        let fonts = super::fonts::font_context();
        let mut config = DocumentConfig {
            viewport: Some(blitz_viewport(&options.media)),
            base_url: Some(String::from(base.clone())),
            net_provider: Some(Arc::new(provider)),
            font_ctx: Some(fonts.clone()),
            // The mode is a field the patched Blitz has and the crates.io one does not, so it
            // is set only when the rules are on. Without them every document is laid out by
            // the CSS rules alone.
            #[cfg(feature = "quirks-mode")]
            quirks_mode: Some(blitz_quirks_mode(quirks_mode)),
            ..DocumentConfig::default()
        };
        if shim.is_some() {
            // A document is in quirks mode only when the rules are on, so without them every
            // document is a standards-mode document and gets the standards-mode sheet alone.
            #[cfg(feature = "quirks-mode")]
            {
                config.ua_stylesheets = user_agent_sheets(quirks_mode == QuirksMode::Quirks);
            }
            #[cfg(not(feature = "quirks-mode"))]
            {
                config.ua_stylesheets = user_agent_sheets(false);
            }
        }
        let (doc, size) = contain("parse", || {
            let doc = HtmlDocument::from_html(&source, config);
            check_tree(&doc, &limits).map(|size| (doc, size))
        })??;
        // The sheets the loader returned while the tree was built are already in the tally.
        work.raise_siblings(size.max_siblings);
        work.raise_elements(size.elements);
        work.count(&doc);
        work.check(&limits)?;
        let mut document = Self {
            doc,
            #[cfg(feature = "quirks-mode")]
            quirks_mode,
            media: options.media,
            errors,
            base,
            limits,
            nodes: size.nodes,
            work,
            poisoned: Cell::new(None),
            layout_stale: Cell::new(false),
            names_stale: Cell::new(false),
            resolved: Cell::new(false),
            layer_cost: Cell::default(),
            blobs: RefCell::default(),
            shim,
            secrets: super::password::Secrets::default(),
            fetches,
            drained: Cell::new(0),
            svgs: super::svg::SvgStore::default(),
            placeholders: std::sync::Mutex::new(super::display_list::PlaceholderContexts::new(
                fonts.clone(),
            )),
            font_ctx: RefCell::new(fonts),
            line_heights: RefCell::new(BTreeMap::new()),
            #[cfg(feature = "quirks-mode")]
            body_colour: RefCell::new(None),
            // The widths the engine gave the text controls, so an unchanged one is not written again.
            widths: RefCell::new(BTreeMap::new()),
            baseline_aligns: RefCell::new(BTreeMap::new()),
            slots: super::slots::SlotSizes::default(),
            top_layer: super::top_layer::TopLayer::default(),
            anchored: super::anchors::Anchored::default(),
        };
        document.shim_parsed_tree()?;
        Ok(document)
    }

    /// Notes that a node was added, removed, or had its text replaced.
    pub(super) fn mark_layout_stale(&self) {
        self.layout_stale.set(true);
        self.names_stale.set(true);
    }

    /// Holds the selectors to the cascade-cost estimate, counting the elements again first when
    /// the document changed.
    fn check_selector_work(&self) -> Result<(), EngineError> {
        if self.names_stale.replace(false) {
            self.work.count(&self.doc);
        }
        Ok(self.work.check(&self.limits)?)
    }

    /// [`EngineError::NeedsResolve`] when the tree changed since the last resolve.
    /// [`EngineError::NeedsResolve`] for a document that was never resolved, or changed since.
    pub(super) const fn check_resolved(&self, operation: &'static str) -> Result<(), EngineError> {
        if self.resolved.get() {
            self.check_layout_fresh(operation)
        } else {
            Err(EngineError::NeedsResolve { operation })
        }
    }

    pub(super) const fn check_layout_fresh(
        &self,
        operation: &'static str,
    ) -> Result<(), EngineError> {
        if self.layout_stale.get() {
            Err(EngineError::NeedsResolve { operation })
        } else {
            Ok(())
        }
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
        // Any change can alter a control's value, attributes, or validity.
        self.touch_forms();
        let result = contain(stage, || f(&mut self.doc));
        if let Err(e) = &result {
            self.note_panic(e, stage);
        }
        result
    }

    /// [`guard_mut`](Self::guard_mut) for a change the engine makes itself, which cannot
    /// alter a control's value, attributes or validity: the form state does not have to be
    /// brought up to date again because of it.
    pub(super) fn guard_mut_own<T>(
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
        if matches!(
            error,
            EngineError::EnginePanic {
                stage: _,
                message: _
            }
        ) && self.poisoned.get().is_none()
        {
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
    pub(super) fn checked_css<'a>(&self, css: &'a str) -> Result<CheckedCss<'a>, EngineError> {
        let report = scan_css(css, &self.limits, &self.base)?;
        if !report.refused.is_empty() {
            let mut log = self.errors.lock().unwrap_or_else(PoisonError::into_inner);
            for target in &report.refused {
                log.push(LoadError::Unresolvable {
                    url: super::loader::shorten(target),
                });
            }
        }
        let text = if report.edits.is_empty() {
            Cow::Borrowed(css)
        } else {
            Cow::Owned(edit::apply(css, &report.edits))
        };
        Ok(CheckedCss {
            text,
            work: report.selector_work,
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
    /// size, its block nesting or count, or the token count of one selector), when the
    /// selectors it adds would put the document over [`Limits::max_selector_work`], or when the
    /// document is at its node limit, and [`EngineError::EnginePanic`] when the engine panicked.
    pub fn add_stylesheet(&mut self, css: &str) -> Result<NodeId, EngineError> {
        self.check_alive()?;
        let original = css;
        let sheet = self.shim_checked(original, None)?;
        let (css, shimmed) = (sheet.checked, sheet.shimmed);
        // The style element and its text node.
        self.limits
            .check(LimitKind::NodeCount, widen(self.nodes.saturating_add(2)))?;
        // The style element is one more element for the selectors to be tried on.
        self.work
            .try_raise_elements(self.work.elements().saturating_add(1), &self.limits)?;
        self.work.try_add(&css.work, &self.limits)?;
        let (id, text) = self.guard_mut("add_stylesheet", |doc| {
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
            let text = edit.create_text_node(&css.text);
            edit.append_children(style, &[text]);
            edit.append_children(host, &[style]);
            (NodeId(style.as_u64()), NodeId(text.as_u64()))
        })?;
        self.nodes = self.nodes.saturating_add(2);
        if let Some(out) = shimmed {
            self.record_sheet(text, original, &out);
        }
        Ok(id)
    }

    /// Sets the viewport, resolution, colour scheme, motion preference, and hover capability the
    /// cascade sees.
    ///
    /// Stylo has no `prefers-reduced-motion` and always hovers, so the CSS shim answers
    /// `@media` rules on `prefers-reduced-motion`, `prefers-color-scheme`, `hover` and
    /// `any-hover` itself. When one of those changes, the stylesheets that use them are shimmed
    /// again and re-parsed; a resize alone touches no stylesheet. A document that reads CSS raw
    /// never matches `prefers-reduced-motion`.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::EnginePanic`] or [`EngineError::Poisoned`], and
    /// [`EngineError::LimitExceeded`] when a re-shimmed stylesheet crosses a CSS limit.
    pub fn set_media(&mut self, media: MediaFeatures) -> Result<(), EngineError> {
        let rescaled = media.viewport.scale() != self.media.viewport.scale();
        self.guard_mut("set_media", |doc| doc.set_viewport(blitz_viewport(&media)))?;
        if rescaled {
            self.guard_mut("set_media", recalculate_overflow)?;
        }
        self.media = media;
        self.reshim_for_media(media)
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
    /// poisoned), [`EngineError::Poisoned`] on a document that already is, and
    /// [`EngineError::LimitExceeded`] for [`LimitKind::SelectorWork`](super::LimitKind) when the
    /// selectors the document holds (a stylesheet a loader returned after the parse, say) are
    /// estimated to cost more than [`Limits::max_selector_work`].
    ///
    /// With the CSS shim, form controls' state is brought up to date first: the mirror
    /// attributes `:valid`, `:invalid`, `:required`, `:optional`, `:placeholder-shown`,
    /// `:user-valid` and `:user-invalid` are rewritten to, and after the cascade the height of
    /// each `field-sizing: content` field (see [`mark_interacted`](Self::mark_interacted)). A
    /// password field the layout gave an editor is masked (see
    /// [`TextFieldState::masked`](super::TextFieldState::masked)).
    pub fn resolve(&mut self, now_seconds: f64) -> Result<(), EngineError> {
        let started = std::time::Instant::now();
        let result = self.resolve_inner(now_seconds);
        let mut cost = self.layer_cost.get();
        cost.resolve = started.elapsed();
        self.layer_cost.set(cost);
        result
    }

    /// The work [`resolve`](Self::resolve) does, without the timing.
    fn resolve_inner(&mut self, now_seconds: f64) -> Result<(), EngineError> {
        self.check_selector_work()?;
        let fetched = self.fetches.load(Ordering::Relaxed);
        let forms = self.forms_stale();
        // Blitz gives a field its editor when it lays the field out.
        let passwords = !self.resolved.get() || self.layout_stale.get();
        if forms {
            self.mirror_form_state()?;
            // `:open`, and the top layer without the elements removed since.
            self.prune_top_layer();
            self.mirror_open()?;
        }
        // `forms` also says the document changed since the last resolve: only then can an
        // element have started to appear.
        let starting = forms && self.mark_starting()?;
        self.advance_discrete(now_seconds)?;
        self.prune_bindings(now_seconds);
        if forms {
            self.note_discrete()?;
            self.note_bindings(now_seconds)?;
        }
        self.guard_mut("resolve", |doc| doc.resolve(now_seconds))?;
        // In quirks mode a table takes its colour from the body (the quirks standard, §3.12).
        // The colour is the body's used colour, which no stylesheet can say, so the engine
        // writes it to the root element and the user-agent sheet reads it from there.
        #[cfg(feature = "quirks-mode")]
        if self.quirks_mode == QuirksMode::Quirks && self.write_body_colour()? {
            self.guard_mut("resolve", |doc| doc.resolve(now_seconds))?;
        }
        if starting {
            // The marked elements now have their starting style; without the marks the engine
            // sees it change and transitions from it.
            let marked = self.starting_marked();
            self.note_starting_values(&marked, now_seconds);
            self.unmark_starting()?;
            self.guard_mut("resolve", |doc| doc.resolve(now_seconds))?;
        }
        // An element that just turned `display: none` with an exit transition stays shown.
        if self.hold_discrete(now_seconds)? {
            self.guard_mut("resolve", |doc| doc.resolve(now_seconds))?;
        }
        if forms {
            self.bind_transitions(now_seconds);
            // Keyframe animations Sparklemotion can bind: the engine drops them in one more cascade.
            let taken = self.take_keyframes(now_seconds)?;
            if !taken.is_empty() {
                self.guard_mut("resolve", |doc| doc.resolve(now_seconds))?;
                // The cascade that cancels an animation still shows its last value; one more
                // restyle of those elements shows their own.
                self.mark_keyframed(&taken)?;
                self.guard_mut("resolve", |doc| doc.resolve(now_seconds))?;
                self.bind_keyframes(taken, now_seconds)?;
            }
        }
        // A text control's line height is the font's own, which the cascade cannot work out.
        // It is worked out on every resolve, not only when the document changed: a font that
        // arrives later changes the line height of the control it is in.
        if self.size_text_controls()? {
            self.guard_mut("resolve", |doc| doc.resolve(now_seconds))?;
        }
        // A text control with no width of its own is as wide as the characters it holds.
        // The width changes the layout around the control, so layout runs again.
        if self.size_text_control_widths()? {
            self.guard_mut("resolve", |doc| doc.resolve(now_seconds))?;
        }
        // A text control's box crosses the line's baseline in Chrome, and sits on it in
        // the engine: the alignment the engine writes puts the box across the baseline, as
        // it is in Chrome, and the text beside the control rides where it rides in Chrome.
        if self.place_text_controls()? {
            self.rebuild_inline_layouts(now_seconds)?;
        }
        // A field's new size changes layout but not its text, so one more pass settles it.
        if self.size_fields_to_content()? {
            self.guard_mut("resolve", |doc| doc.resolve(now_seconds))?;
        }
        if passwords && self.mask_new_passwords()? {
            self.guard_mut("resolve", |doc| doc.resolve(now_seconds))?;
        }
        // Top-layer elements placed against their anchors need the layout just made, and their
        // new place one more.
        if self.position_anchored()? {
            self.guard_mut("resolve", |doc| doc.resolve(now_seconds))?;
        }
        // An `<svg>` needs its computed colours to be written out, and its new size one more
        // layout.
        if self.sync_svgs()? {
            self.guard_mut("resolve", |doc| doc.resolve(now_seconds))?;
        }
        // `font-optical-sizing` as cascaded, for the rule that sets the optical size.
        if self.mirror_optical_sizing()? {
            self.guard_mut("resolve", |doc| doc.resolve(now_seconds))?;
        }
        self.forms_synced();
        self.drained.set(fetched);
        self.layout_stale.set(false);
        self.resolved.set(true);
        // Scroll-driven animations read the layout and scroll offsets just settled, so they run
        // after it; a changed value needs one more pass.
        if self.run_scroll_timelines()? {
            self.guard_mut("resolve", |doc| doc.resolve(now_seconds))?;
            self.layout_stale.set(false);
        }
        if forms {
            self.record_displayed();
        }
        // A box whose transform empties it must not take the pointer events meant for what
        // is under it.
        self.clear_emptied_transforms()?;
        self.report_undecoded_images();
        Ok(())
    }

    /// Builds the box tree again, so that the line boxes of an inline container are built
    /// again with it.
    ///
    /// Blitz builds the line boxes of an inline container when the container's box tree is
    /// built, and reads the properties that place a box in the line (`vertical-align`) at
    /// that moment. A style the engine writes afterwards therefore reaches the box it is on
    /// but not the line the box stands in, and the line keeps the position it had. The
    /// engine asks for the whole tree to be built again, once, when it has written a style
    /// the line boxes read.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::EnginePanic`] when the engine panicked (the document is then
    /// poisoned), and [`EngineError::Poisoned`] on a document that already is.
    fn rebuild_inline_layouts(&mut self, now_seconds: f64) -> Result<(), EngineError> {
        self.guard_mut("rebuild_inline_layouts", |doc| {
            // With the incremental layout off, every node is built again in the resolve.
            doc.set_incremental_layout(false);
            doc.resolve(now_seconds);
            doc.set_incremental_layout(true);
        })
    }

    /// True when a resource was answered after the last resolve started, so the next resolve
    /// has something to take in: an image or a font that arrived while styles were computed.
    #[must_use]
    pub fn has_pending_resources(&self) -> bool {
        self.fetches.load(Ordering::Relaxed) != self.drained.get()
    }

    /// Forces pending style changes through the cascade at `now_seconds`. Call it between
    /// removing and re-adding a class to make the animation restart: edits made without a
    /// flush in between are folded into one restyle that sees no change.
    ///
    /// # Errors
    ///
    /// The same as [`resolve`](Self::resolve).
    pub fn flush_styles(&mut self, now_seconds: f64) -> Result<(), EngineError> {
        self.check_selector_work()?;
        self.guard_mut("flush_styles", |doc| doc.resolve(now_seconds))?;
        self.layout_stale.set(false);
        self.resolved.set(true);
        Ok(())
    }

    /// True while an animation or transition needs another resolve. False on a poisoned
    /// document.
    #[must_use]
    pub fn is_animating(&self) -> bool {
        let leaving = self.shim.as_ref().is_some_and(|s| s.discrete.is_running());
        leaving
            || self
                .guard("is_animating", |doc| doc.is_animating())
                .unwrap_or(false)
    }

    /// What the last resolve and the last display list build cost, and leaves the counters at
    /// zero so the next reading covers only the work done since.
    ///
    /// The paint layers are not counted here: they belong to the paint backend, which has its
    /// own counters.
    #[must_use]
    pub fn take_layer_cost(&self) -> crate::domain::frame_cost::LayerCost {
        self.layer_cost
            .replace(crate::domain::frame_cost::LayerCost::default())
    }

    /// The limits this document was parsed under.
    #[must_use]
    pub const fn limits(&self) -> Limits {
        self.limits
    }

    /// The rendering mode the document's doctype puts it in.
    ///
    /// A document with no doctype, or with a doctype from before HTML 4, is a quirks-mode
    /// document: browsers lay it out by the rules of the quirks-mode standard
    /// (<https://quirks.spec.whatwg.org/>) rather than by the CSS rules alone. The mode is
    /// read off the doctype the way the HTML parser reads it, so it is the mode the document
    /// is laid out by.
    #[cfg(feature = "quirks-mode")]
    #[must_use]
    pub const fn quirks_mode(&self) -> QuirksMode {
        self.quirks_mode
    }

    /// Whether the document is in quirks mode, which the quirks-mode rules apply to.
    ///
    /// A document without the rules on is laid out by the CSS rules alone, so it is never in
    /// quirks mode.
    #[must_use]
    pub fn in_quirks_mode(&self) -> bool {
        #[cfg(feature = "quirks-mode")]
        let quirks = self.quirks_mode == QuirksMode::Quirks;
        #[cfg(not(feature = "quirks-mode"))]
        let quirks = false;
        quirks
    }

    /// Sets whether the quirks-mode rules that fill the viewport apply to this document.
    ///
    /// The rules (the quirks standard, §3.6 and §3.7) fill the viewport. A document laid
    /// out into a box of its own, rather than into the viewport, has no viewport to fill, so
    /// the rules do not apply to it: it is laid out by the CSS rules alone.
    #[cfg(feature = "quirks-mode")]
    pub fn set_quirks_fills_viewport(&mut self, fills: bool) {
        self.doc.set_quirks_fills_viewport(fills);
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
