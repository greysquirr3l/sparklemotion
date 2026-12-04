//! `HtmlDocument`: a GPUI view that shows an HTML and CSS document.
//!
//! The view holds two things: the document model, an entity of its own that owns the engine
//! document, and a [`Painter`] that keeps fonts, images and rasters between frames. Each frame
//! it renders a [`DocumentElement`], which takes part in GPUI layout like any other element,
//! passes the viewport, scale and colour scheme to the engine through the application layer,
//! and paints the display list at its origin.
//!
//! A frame with no edit, no resize, no appearance change and nothing animating or loading does
//! no style or layout work and builds no display list: the element paints the last frame again.
//!
//! The view sits in an ordinary GPUI layout:
//!
//! ```no_run
//! use gpui::{AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Window, div};
//! use ohmy::adapters::primary::document::HtmlDocument;
//!
//! struct Shell {
//!     page: Entity<HtmlDocument>,
//! }
//!
//! impl Render for Shell {
//!     fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
//!         // The document's flex parent needs `min_h_0` and `flex_1`, or a tall document grows
//!         // the column instead of being clipped to it.
//!         div().flex().flex_col().size_full().child(div().min_h_0().flex_1().child(self.page.clone()))
//!     }
//! }
//! ```
//!
//! All author CSS (stylesheets, `<style>` blocks, inline `style` attributes) goes through the
//! CSS shim before it reaches the engine, and the shim runs again when the media features it
//! answers change. The capability table the shim consults is part of the
//! [`EngineOptions`] the document is made with.

mod cursor;
mod element;
mod events;
mod input;
#[cfg(test)]
mod input_tests;
mod media;
mod model;
#[cfg(test)]
mod portable_tests;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, IntoElement, Render, Subscription, Window,
};

use crate::adapters::primary::paint::{PaintStats, Painter};
use crate::adapters::secondary::engine::{EngineDocument, EngineError, EngineOptions, LoadError};
use crate::application::present_frame::{Frame, PresentStats};
use crate::domain::ids::NodeId;
use crate::domain::viewport::MediaFeatures;

pub use element::DocumentElement;
pub use events::{DomEvent, DomEventKind};
pub use model::DocumentModel;

/// How the document is sized in its parent's layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sizing {
    /// Fill the parent; the parent's size is the document's viewport. Content taller than
    /// that is clipped.
    #[default]
    Fill,
    /// Take the parent's width and as much height as the content needs, like a block of text.
    /// `vh` units are relative to the window.
    ContentHeight,
}

/// What a document reports to its subscribers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentEvent {
    /// A new frame was built: after an edit, a resize, an appearance change or an animation
    /// step.
    Presented {
        /// The edit count the frame reflects.
        revision: u64,
    },
    /// A resource could not be loaded; the document renders without it.
    ResourceFailed(LoadError),
    /// The engine failed to present a frame; the last good frame stays on screen.
    Failed(String),
}

/// Work done by a document over its lifetime, for tests and diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DocumentStats {
    /// Style, layout and display list work.
    pub present: PresentStats,
    /// Paint work.
    pub paint: PaintStats,
}

/// A handle to a document's model for queries and edits, usable away from the view. An edit
/// through it marks the document for a new frame.
#[derive(Debug, Clone)]
pub struct DocumentHandle {
    model: Entity<DocumentModel>,
}

impl DocumentHandle {
    /// Runs `f` on the engine document for queries.
    pub fn read<R>(&self, cx: &App, f: impl FnOnce(&EngineDocument) -> R) -> R {
        f(self.model.read(cx).engine())
    }

    /// Runs `f` on the engine document for edits, then schedules a new frame.
    pub fn update<R>(&self, cx: &mut App, f: impl FnOnce(&mut EngineDocument) -> R) -> R {
        self.model.update(cx, |model, cx| model.edit(cx, f))
    }

    /// The frame for `media`, as the element presents it before painting: the last frame when
    /// nothing changed, otherwise a new one. For drawing a document outside a window
    /// (snapshots, tests). `None` until a frame could be built.
    pub fn present(&self, media: MediaFeatures, cx: &mut App) -> Option<Arc<Frame>> {
        self.model.update(cx, |model, cx| model.frame(media, cx))
    }

    /// The frame painted last, if any.
    pub fn frame(&self, cx: &App) -> Option<Arc<Frame>> {
        self.model.read(cx).current()
    }

    /// The first element that matches `selector`.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidSelector`] when the selector does not parse.
    pub fn query_selector(&self, cx: &App, selector: &str) -> Result<Option<NodeId>, EngineError> {
        self.read(cx, |doc| doc.query_selector(selector))
    }
}

/// A view that shows an HTML and CSS document.
///
/// ```no_run
/// use gpui::AppContext as _;
/// use ohmy::adapters::primary::document::HtmlDocument;
///
/// # fn open(cx: &mut gpui::App) -> Result<(), ohmy::adapters::secondary::engine::EngineError> {
/// let page = HtmlDocument::new("<h1>Hello</h1>", "h1 { color: teal }", cx)?;
/// let page = cx.new(|_| page);
/// page.update(cx, |page, cx| page.set_variable("--accent", "tomato", cx))?;
/// # Ok(())
/// # }
/// ```
pub struct HtmlDocument {
    model: Entity<DocumentModel>,
    painter: Rc<RefCell<Painter>>,
    sizing: Sizing,
    subscriptions: Vec<Subscription>,
}

impl EventEmitter<DocumentEvent> for HtmlDocument {}

impl std::fmt::Debug for HtmlDocument {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HtmlDocument")
            .field("sizing", &self.sizing)
            .finish_non_exhaustive()
    }
}

fn painter() -> Painter {
    #[cfg(feature = "raster-effects")]
    {
        Painter::with_raster(Box::new(
            crate::adapters::secondary::raster::TinySkiaRasterizer::new(),
        ))
    }
    #[cfg(not(feature = "raster-effects"))]
    {
        Painter::new()
    }
}

impl HtmlDocument {
    /// A document from `html` with `css` added as an author stylesheet (pass `""` for none),
    /// with default options. Put it in an entity with `cx.new(|_| document)`.
    ///
    /// # Errors
    ///
    /// Returns the [`EngineError`] of a document or stylesheet the engine refuses.
    pub fn new(html: &str, css: &str, cx: &mut App) -> Result<Self, EngineError> {
        Self::with_options(html, css, EngineOptions::default(), cx)
    }

    /// [`new`](Self::new) with options: a base URL and resource loader, limits, the capability
    /// table, raw CSS.
    ///
    /// # Errors
    ///
    /// Returns the [`EngineError`] of a document or stylesheet the engine refuses.
    pub fn with_options(
        html: &str,
        css: &str,
        options: EngineOptions,
        cx: &mut App,
    ) -> Result<Self, EngineError> {
        let model = DocumentModel::new(html, css, options)?;
        Ok(Self {
            model: cx.new(|_| model),
            painter: Rc::new(RefCell::new(painter())),
            sizing: Sizing::default(),
            subscriptions: Vec::new(),
        })
    }

    /// Sets how the document is sized in its parent.
    #[must_use]
    pub const fn sizing(mut self, sizing: Sizing) -> Self {
        self.sizing = sizing;
        self
    }

    /// Replaces the document. Stylesheets added with [`add_stylesheet`](Self::add_stylesheet)
    /// are kept.
    ///
    /// # Errors
    ///
    /// Returns the [`EngineError`] of a document the engine refuses; the old one stays.
    pub fn set_html(&mut self, html: &str, cx: &mut Context<'_, Self>) -> Result<(), EngineError> {
        self.model.update(cx, |model, cx| model.set_html(html, cx))
    }

    /// Adds an author stylesheet after the others.
    ///
    /// # Errors
    ///
    /// Returns the [`EngineError`] of a stylesheet over a limit.
    pub fn add_stylesheet(
        &mut self,
        css: &str,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), EngineError> {
        self.model
            .update(cx, |model, cx| model.add_stylesheet(css, cx))
    }

    /// Sets a `--custom-property` on the root element, for theming from Rust.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidName`] for a name that is not `--something`, and
    /// [`EngineError::NodeNotFound`] for a document without a root element.
    pub fn set_variable(
        &mut self,
        name: &str,
        value: &str,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), EngineError> {
        self.handle().update(cx, |doc| {
            let root = doc.root().ok_or(EngineError::NodeNotFound(NodeId(0)))?;
            doc.set_custom_property(root, name, value)
        })
    }

    /// Calls `handler` when an element matching `selector`, or one inside it, is clicked. The
    /// event bubbles: a click on a nested element reaches handlers on its ancestors too, each
    /// with its own `current_target`.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidSelector`] when the selector does not parse.
    pub fn on_click(
        &mut self,
        selector: &str,
        handler: impl Fn(&DomEvent, &mut Window, &mut App) + 'static,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), EngineError> {
        self.on(DomEventKind::Click, selector, handler, cx)
    }

    /// Calls `handler` when a form matching `selector` is submitted: a submit button inside it
    /// was clicked.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidSelector`] when the selector does not parse.
    pub fn on_submit(
        &mut self,
        selector: &str,
        handler: impl Fn(&DomEvent, &mut Window, &mut App) + 'static,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), EngineError> {
        self.on(DomEventKind::Submit, selector, handler, cx)
    }

    /// Calls `handler` as the value of a form control matching `selector` changes while the
    /// user types. The form controls fire it (T13).
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidSelector`] when the selector does not parse.
    pub fn on_input(
        &mut self,
        selector: &str,
        handler: impl Fn(&DomEvent, &mut Window, &mut App) + 'static,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), EngineError> {
        self.on(DomEventKind::Input, selector, handler, cx)
    }

    /// Calls `handler` when the value of a form control matching `selector` is committed. The
    /// form controls fire it (T13).
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidSelector`] when the selector does not parse.
    pub fn on_change(
        &mut self,
        selector: &str,
        handler: impl Fn(&DomEvent, &mut Window, &mut App) + 'static,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), EngineError> {
        self.on(DomEventKind::Change, selector, handler, cx)
    }

    /// Calls `handler` when something is dropped on an element matching `selector`.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidSelector`] when the selector does not parse.
    pub fn on_drop(
        &mut self,
        selector: &str,
        handler: impl Fn(&DomEvent, &mut Window, &mut App) + 'static,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), EngineError> {
        let kind = DomEventKind::Drop {
            paths: Vec::new(),
            dragged: None,
        };
        self.on(kind, selector, handler, cx)
    }

    fn on(
        &self,
        kind: DomEventKind,
        selector: &str,
        handler: impl Fn(&DomEvent, &mut Window, &mut App) + 'static,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), EngineError> {
        self.model.update(cx, |model, _| {
            model.add_handler(kind, selector, Rc::new(handler))
        })
    }

    /// A handle for queries and edits.
    #[must_use]
    pub fn handle(&self) -> DocumentHandle {
        DocumentHandle {
            model: self.model.clone(),
        }
    }

    /// Work done so far.
    #[must_use]
    pub fn stats(&self, cx: &App) -> DocumentStats {
        DocumentStats {
            present: self.model.read(cx).stats(),
            paint: self
                .painter
                .try_borrow()
                .map_or_else(|_| PaintStats::default(), |p| p.stats()),
        }
    }

    /// Repaints when the model changes, re-emits its events, and follows the window's
    /// appearance. Done on the first render, where the window is known.
    fn connect(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.subscriptions.is_empty() {
            return;
        }
        self.subscriptions
            .push(cx.observe(&self.model, |_, _, cx| cx.notify()));
        self.subscriptions.push(
            cx.subscribe(&self.model, |_, _, event: &DocumentEvent, cx| {
                cx.emit(event.clone());
            }),
        );
        self.subscriptions
            .push(cx.observe_window_appearance(window, |_, _, cx| cx.notify()));
    }
}

impl Render for HtmlDocument {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        self.connect(window, cx);
        DocumentElement::new(self.model.clone(), Rc::clone(&self.painter), self.sizing)
    }
}
