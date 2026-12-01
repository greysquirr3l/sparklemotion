//! The document handle: parse HTML, add stylesheets, set the viewport and media features,
//! and resolve styles and layout.

use std::sync::{Arc, PoisonError};

use blitz_dom::{DocumentConfig, QualName, local_name, ns};
use blitz_html::HtmlDocument;
use blitz_traits::net::Url;
use blitz_traits::shell::{ColorScheme as BlitzScheme, Viewport as BlitzViewport};

use crate::domain::ids::NodeId;
use crate::domain::viewport::{ColorScheme, MediaFeatures};

use super::error::EngineError;
use super::limits::Limits;
use super::loader::{ErrorSink, LoadError, LoaderNetProvider, ResourceLoader};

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
    errors: ErrorSink,
    pub(super) limits: Limits,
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
    /// Returns [`EngineError::InvalidBaseUrl`] or [`EngineError::TooLarge`].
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
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidBaseUrl`] for a base URL that is not absolute, and
    /// [`EngineError::TooLarge`] when `html` is over the text limit.
    pub fn from_html(html: &str, options: EngineOptions) -> Result<Self, EngineError> {
        super::prefs::apply();
        options.limits.check_text("html", html.len())?;
        let base_url = options
            .base_url
            .map(|text| {
                Url::parse(&text)
                    .map(String::from)
                    .map_err(|_| EngineError::InvalidBaseUrl { url: text })
            })
            .transpose()?;
        let errors = ErrorSink::default();
        let provider = LoaderNetProvider::new(
            options.loader,
            options.limits.max_resource_bytes,
            Arc::clone(&errors),
        );
        let config = DocumentConfig {
            viewport: Some(blitz_viewport(&options.media)),
            base_url,
            net_provider: Some(Arc::new(provider)),
            ..DocumentConfig::default()
        };
        Ok(Self {
            doc: HtmlDocument::from_html(html, config),
            media: options.media,
            errors,
            limits: options.limits,
        })
    }

    /// Adds an author stylesheet after the ones the document already has and returns the
    /// `<style>` element that holds it.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::TooLarge`] when `css` is over the text limit.
    pub fn add_stylesheet(&mut self, css: &str) -> Result<NodeId, EngineError> {
        self.limits.check_text("stylesheet", css.len())?;
        let html = || QualName::new(None, ns!(html), local_name!("style"));
        let host = self
            .doc
            .find_head_node()
            .map(|n| n.id)
            .or_else(|| self.doc.try_root_element().map(|n| n.id))
            .unwrap_or_else(|| self.doc.root_node().id);
        let mut edit = self.doc.mutate();
        let style = edit.create_element(html(), Vec::new());
        let text = edit.create_text_node(css);
        edit.append_children(style, &[text]);
        edit.append_children(host, &[style]);
        Ok(NodeId(style.as_u64()))
    }

    /// Sets the viewport, resolution, colour scheme, and motion preference the cascade sees.
    ///
    /// `prefers-reduced-motion` is stored but cannot reach Stylo: the engine has no such
    /// media feature (see `docs/css-support-matrix.md`), so the host must apply it itself.
    pub fn set_media(&mut self, media: MediaFeatures) {
        self.media = media;
        self.doc.set_viewport(blitz_viewport(&media));
    }

    /// The media features last set.
    #[must_use]
    pub const fn media(&self) -> MediaFeatures {
        self.media
    }

    /// Runs the cascade and layout. `now_seconds` is the caller's animation clock; the engine
    /// never reads a clock of its own.
    pub fn resolve(&mut self, now_seconds: f64) {
        self.doc.resolve(now_seconds);
    }

    /// Forces pending style changes through the cascade at `now_seconds`. Call it between
    /// removing and re-adding a class to make the animation restart: edits made without a
    /// flush in between are folded into one restyle that sees no change.
    pub fn flush_styles(&mut self, now_seconds: f64) {
        self.doc.resolve(now_seconds);
    }

    /// True while an animation or transition needs another resolve.
    #[must_use]
    pub fn is_animating(&self) -> bool {
        self.doc.is_animating()
    }

    /// The root `<html>` element, if the document has one.
    #[must_use]
    pub fn root(&self) -> Option<NodeId> {
        self.doc.try_root_element().map(|n| NodeId(n.id.as_u64()))
    }

    /// Takes the resource failures recorded since the last call. The engine asks for
    /// resources while parsing and resolving, where there is no caller to return an error to.
    /// At most 256 are kept; when a document produced more, the list ends with a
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
