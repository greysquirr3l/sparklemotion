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
//! use sparklemotion::adapters::primary::document::HtmlDocument;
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

mod actions;
#[cfg(test)]
mod animation_tests;
mod cursor;
mod drag;
#[cfg(test)]
mod drag_tests;
mod drops;
mod element;
mod events;
mod fields;
#[cfg(test)]
mod focus_tests;
#[cfg(test)]
mod forms_tests;
#[cfg(feature = "hot-reload")]
mod hot_reload;
mod input;
#[cfg(test)]
mod input_tests;
pub mod keys;
mod media;
mod menu_view;
mod model;
mod mount;
#[cfg(test)]
mod observe_tests;
#[cfg(test)]
mod portable_tests;
#[cfg(test)]
mod recipes_tests;
#[cfg(test)]
mod scroll_snap_tests;
mod scrollbars;
mod slots;
#[cfg(test)]
mod slots_tests;
mod template;
#[cfg(test)]
mod template_tests;
#[cfg(test)]
mod tests;
mod theme;
mod top_layer;
mod window;
#[cfg(test)]
mod window_tests;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div,
};

use crate::adapters::primary::paint::{PaintStats, Painter};
use crate::adapters::secondary::css_shim::{Capabilities, Capability};
use crate::adapters::secondary::engine::{EngineDocument, EngineError, EngineOptions, LoadError};
use crate::application::patch_template::MountedTemplate;
use crate::application::present_frame::{Frame, PresentStats};
use crate::domain::geometry::Point;
use crate::domain::ids::NodeId;
use crate::domain::scroll::ScrollState;
use crate::domain::viewport::MediaFeatures;

pub use drag::{DragPreview, DraggedElement};
pub use element::DocumentElement;
pub use events::{DomEvent, DomEventKind};
#[cfg(feature = "hot-reload")]
pub use hot_reload::{HotReloadError, POLL as HOT_RELOAD_POLL};
pub use model::{
    DocumentModel, IntersectionEntry, IntersectionOptions, Menu, MenuOption, ObserverId,
};
pub use mount::MountError;
pub use template::{
    Binder, DocumentTemplate, EventHandler, css, event_handler, html_document, slot_view,
};
pub use window::{WINDOW_CONTROLS_INSET, transparent_titlebar};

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
    /// Something the document asked for does not work as written (an opaque background
    /// under a window material); the document still renders.
    Warning(String),
    /// The window started or stopped being presented (minimised, on another space, covered).
    VisibilityChanged(crate::domain::window::Visibility),
    /// The window became the active window, or stopped being it.
    ActiveChanged(bool),
    /// The window entered or left fullscreen.
    FullscreenChanged(bool),
}

/// Work done by a document over its lifetime, for tests and diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DocumentStats {
    /// Style, layout and display list work.
    pub present: PresentStats,
    /// Paint work.
    pub paint: PaintStats,
    /// What the last frame cost, layer by layer.
    ///
    /// The resolve and build layers are the engine's, and are zero when the last frame reused
    /// the one before it.
    pub frame: crate::domain::frame_cost::LayerCost,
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

    /// The scroll offset and range of `node`'s scroll container (the root element for the
    /// document), as painted last: what scroll timelines read. `None` when it does not scroll.
    pub fn scroll_state(&self, cx: &App, node: NodeId) -> Option<ScrollState> {
        self.model.read(cx).scroll_state(node)
    }

    /// The first element that matches `selector`.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidSelector`] when the selector does not parse.
    pub fn query_selector(&self, cx: &App, selector: &str) -> Result<Option<NodeId>, EngineError> {
        self.read(cx, |doc| doc.query_selector(selector))
    }

    /// Removes `class` from `node`, flushes the styles, and adds it back, so that an
    /// animation the class starts runs again from the beginning.
    ///
    /// The flush is what makes it a restart: without it the cascade would see no change, and
    /// the animation would keep running instead of starting over.
    ///
    /// # Errors
    ///
    /// Returns the [`EngineError`] of the class change or of the flush.
    pub fn restart_class(
        &self,
        node: NodeId,
        class: &str,
        cx: &mut App,
    ) -> Result<(), EngineError> {
        self.model
            .update(cx, |model, cx| model.restart_class(node, class, cx))
    }
}

/// A view that shows an HTML and CSS document.
///
/// ```no_run
/// use gpui::AppContext as _;
/// use sparklemotion::adapters::primary::document::HtmlDocument;
///
/// # fn open(cx: &mut gpui::App) -> Result<(), sparklemotion::adapters::secondary::engine::EngineError> {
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
    /// Whether overlay scrollbars are painted over the scroll containers.
    scrollbars: bool,
    focus: FocusHandle,
    /// Focus is being handed to the window's next tab stop.
    leaving: bool,
    subscriptions: Vec<Subscription>,
    /// The template the body was written from, when it was.
    template: Option<MountedTemplate>,
    /// What keeps a bound document following its state: the subscription, and the state
    /// itself, which lives as long as the document showing it.
    bindings: Vec<(Subscription, gpui::AnyEntity)>,
    /// The theme whose tokens the root holds, when one was applied.
    theme: Option<crate::domain::theme::Theme>,
    /// What the document last told and heard from its window (see `window`).
    window: window::WindowState,
    /// Stylesheets watched on disk (see `hot_reload`); each watch ends with the document.
    #[cfg(feature = "hot-reload")]
    watches: Vec<gpui::Task<()>>,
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
    /// with default options and the view's capabilities ([`capabilities`](Self::capabilities)).
    /// Put it in an entity with `cx.new(|_| document)`.
    ///
    /// # Errors
    ///
    /// Returns the [`EngineError`] of a document or stylesheet the engine refuses.
    pub fn new(html: &str, css: &str, cx: &mut App) -> Result<Self, EngineError> {
        let options = EngineOptions::default().with_capabilities(Self::capabilities());
        Self::with_options(html, css, options, cx)
    }

    /// What a document shown in this view supports beyond the engine alone, for the CSS shim
    /// to answer `@supports` with: the engine's defaults, plus `position: sticky` (the view
    /// positions sticky boxes as their scroller moves) and `scroll-padding` (focus scrolling keeps
    /// the document's `scroll-padding-top` clear), `app-region` (the view
    /// registers drag areas with the window), and popovers, `:open` and anchor positioning (the
    /// view opens and dismisses popovers and dialogs, and the engine places them).
    #[must_use]
    pub fn capabilities() -> Capabilities {
        Capabilities::default()
            .with(Capability::PositionSticky, true)
            .with(Capability::ScrollPadding, true)
            .with(Capability::AppRegion, true)
            .with(Capability::PopoverOpen, true)
            .with(Capability::Open, true)
            .with(Capability::AnchorPositioning, true)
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
        keys::bind_keys(cx);
        let mut document = Self {
            model: cx.new(|_| model),
            painter: Rc::new(RefCell::new(painter())),
            sizing: Sizing::default(),
            scrollbars: true,
            focus: cx.focus_handle().tab_stop(true),
            leaving: false,
            subscriptions: Vec::new(),
            template: None,
            bindings: Vec::new(),
            theme: None,
            window: window::WindowState::default(),
            #[cfg(feature = "hot-reload")]
            watches: Vec::new(),
        };
        document.follow_theme(cx)?;
        Ok(document)
    }

    /// Sets how the document is sized in its parent.
    #[must_use]
    pub const fn sizing(mut self, sizing: Sizing) -> Self {
        self.sizing = sizing;
        self
    }

    /// Sets whether the document paints overlay scrollbars over its scroll containers.
    ///
    /// A host that draws its own scrollbars, or a reftest against a browser that hides its
    /// scrollbars, turns them off.
    #[must_use]
    pub const fn scrollbars(mut self, on: bool) -> Self {
        self.scrollbars = on;
        self
    }

    /// Whether the document paints overlay scrollbars over its scroll containers.
    #[must_use]
    pub const fn has_scrollbars(&self) -> bool {
        self.scrollbars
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

    /// Scrolls the container of `node` to `to`, in CSS pixels from the start of its content.
    ///
    /// This is an absolute scroll, the way `scrollTo` is: the container goes to the place
    /// rather than moving from where it is, so a container that snaps takes the position
    /// nearest to it, whichever way it points, and passes over the areas marked
    /// `scroll-snap-stop: always`.
    ///
    /// Returns false when `node` does not scroll, or is already at `to`.
    pub fn scroll_to(&mut self, node: NodeId, to: Point, cx: &mut Context<'_, Self>) -> bool {
        self.model
            .update(cx, |model, cx| model.scroll_to(node, to, cx))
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
            .map(|_| ())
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
        self.on(
            DomEventKind::Submit { values: Vec::new() },
            selector,
            handler,
            cx,
        )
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

    /// Calls `handler` when a link matching `selector` is clicked.
    ///
    /// The document never follows a link itself. The event carries the `href` of the link as
    /// it is written, so the handler can decide where to go — and can refuse to go anywhere.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidSelector`] when the selector does not parse.
    pub fn on_navigate(
        &mut self,
        selector: &str,
        handler: impl Fn(&DomEvent, &mut Window, &mut App) + 'static,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), EngineError> {
        self.on(
            DomEventKind::Navigate {
                href: String::new(),
            },
            selector,
            handler,
            cx,
        )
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

    /// Calls `handler` when a drag starts on a `draggable=true` element matching `selector`.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidSelector`] when the selector does not parse.
    pub fn on_drag_start(
        &mut self,
        selector: &str,
        handler: impl Fn(&DomEvent, &mut Window, &mut App) + 'static,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), EngineError> {
        self.on(DomEventKind::DragStart, selector, handler, cx)
    }

    /// Calls `handler` when a drag moves onto an element matching `selector`.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidSelector`] when the selector does not parse.
    pub fn on_drag_over(
        &mut self,
        selector: &str,
        handler: impl Fn(&DomEvent, &mut Window, &mut App) + 'static,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), EngineError> {
        self.on(DomEventKind::DragOver, selector, handler, cx)
    }

    /// Watches how much of each of `targets` shows inside a root (the viewport, or an element
    /// in `options`), and calls `callback` with the targets that crossed one of the thresholds:
    /// every target once at first, then on crossings. It is evaluated after layout and after
    /// scrolls, not every frame.
    pub fn observe_intersection(
        &mut self,
        options: IntersectionOptions,
        targets: &[NodeId],
        callback: impl Fn(&[IntersectionEntry], &mut Window, &mut App) + 'static,
        cx: &mut Context<'_, Self>,
    ) -> ObserverId {
        let id = self.model.update(cx, |model, _| {
            model.add_observer(options, targets, Rc::new(callback))
        });
        cx.notify();
        id
    }

    /// Stops an intersection observer.
    pub fn unobserve(&mut self, observer: ObserverId, cx: &mut Context<'_, Self>) {
        self.model
            .update(cx, |model, _| model.remove_observer(observer));
    }

    /// The text selected in the document, if any.
    #[must_use]
    pub fn selected_text(&self, cx: &App) -> Option<String> {
        self.model.read(cx).selected_text()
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

    /// The element focused in the document, if any.
    #[must_use]
    pub fn focused(&self, cx: &App) -> Option<NodeId> {
        self.model.read(cx).focused()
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
        let present_cost = self.model.read(cx).present_cost();
        let paint_cost = self.painter.try_borrow().map_or_else(
            |_| crate::domain::frame_cost::LayerCost::default(),
            |p| p.last_frame_cost(),
        );
        DocumentStats {
            present: self.model.read(cx).stats(),
            paint: self
                .painter
                .try_borrow()
                .map_or_else(|_| PaintStats::default(), |p| p.stats()),
            frame: present_cost.added(&paint_cost),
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
        // The window's state, for the document; the document's material, for the window.
        self.subscriptions
            .push(cx.observe_window_activation(window, Self::sync_window));
        self.subscriptions
            .push(cx.observe_window_bounds(window, Self::sync_window));
        self.subscriptions
            .push(cx.observe_window_visibility(window, Self::on_window_visibility));
        // The app's theme, written into the document before the frame that switches it.
        self.subscriptions.push(
            cx.observe_global::<crate::adapters::primary::theme::ActiveTheme>(
                Self::on_theme_changed,
            ),
        );
        self.on_theme_changed(cx);
        let focus = self.focus.clone();
        self.subscriptions
            .push(cx.on_focus(&focus, window, Self::on_focus_in));
        self.subscriptions
            .push(cx.on_blur(&focus, window, Self::on_focus_lost));
        // Whether Shift was held on the last keystroke anywhere in the app, so focus arriving
        // from a native view's Shift-Tab enters at the last stop.
        let model = self.model.downgrade();
        self.subscriptions
            .push(cx.intercept_keystrokes(move |event, _, cx| {
                let shift = event.keystroke.modifiers.shift;
                if model.update(cx, |model, _| model.set_shift(shift)).is_err() {
                    // The document is gone; its subscription goes with it.
                }
            }));
    }
}

impl Render for HtmlDocument {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        self.connect(window, cx);
        self.sync_window(window, cx);
        // A content-height document is laid out into a box of its own rather than into the
        // viewport, so the quirks-mode rules that fill the viewport do not apply to it.
        #[cfg(feature = "quirks-mode")]
        {
            let fills_viewport = matches!(self.sizing, Sizing::Fill);
            self.model.update(cx, |model, _| {
                model.set_quirks_fills_viewport(fills_viewport);
            });
        }
        let element = DocumentElement::new(
            self.model.clone(),
            Rc::clone(&self.painter),
            self.sizing,
            self.focus.clone(),
            cx.entity(),
        );
        let dragged = drag::DraggedElement {
            source: self.model.clone(),
        };
        let model = self.model.read(cx);
        let mut context = keys::KEY_CONTEXT.to_owned();
        if model.focused_field().is_some() {
            context.push(' ');
            context.push_str(keys::FIELD_CONTEXT);
        }
        if model.menu().is_some() {
            context.push(' ');
            context.push_str(keys::MENU_CONTEXT);
        }
        let frame = div()
            .id("sparklemotion-document")
            .track_focus(&self.focus)
            .key_context(context.as_str())
            .on_action(cx.listener(Self::on_focus_next))
            .on_action(cx.listener(Self::on_focus_previous))
            .on_action(cx.listener(Self::on_activate))
            .on_action(cx.listener(Self::on_line_up))
            .on_action(cx.listener(Self::on_line_down))
            .on_action(cx.listener(Self::on_page_up))
            .on_action(cx.listener(Self::on_page_down))
            .on_action(cx.listener(Self::on_top))
            .on_action(cx.listener(Self::on_bottom))
            .on_action(cx.listener(Self::on_copy))
            .on_action(cx.listener(Self::on_backspace))
            .on_action(cx.listener(Self::on_delete))
            .on_action(cx.listener(Self::on_delete_word_left))
            .on_action(cx.listener(Self::on_delete_word_right))
            .on_action(cx.listener(Self::on_left))
            .on_action(cx.listener(Self::on_right))
            .on_action(cx.listener(Self::on_up))
            .on_action(cx.listener(Self::on_down))
            .on_action(cx.listener(Self::on_word_left))
            .on_action(cx.listener(Self::on_word_right))
            .on_action(cx.listener(Self::on_line_start))
            .on_action(cx.listener(Self::on_line_end))
            .on_action(cx.listener(Self::on_text_start))
            .on_action(cx.listener(Self::on_text_end))
            .on_action(cx.listener(Self::on_select_left))
            .on_action(cx.listener(Self::on_select_right))
            .on_action(cx.listener(Self::on_select_up))
            .on_action(cx.listener(Self::on_select_down))
            .on_action(cx.listener(Self::on_select_word_left))
            .on_action(cx.listener(Self::on_select_word_right))
            .on_action(cx.listener(Self::on_select_line_start))
            .on_action(cx.listener(Self::on_select_line_end))
            .on_action(cx.listener(Self::on_select_all))
            .on_action(cx.listener(Self::on_copy_text))
            .on_action(cx.listener(Self::on_cut))
            .on_action(cx.listener(Self::on_paste))
            .on_action(cx.listener(Self::on_newline))
            .on_action(cx.listener(Self::on_menu_next))
            .on_action(cx.listener(Self::on_menu_previous))
            .on_action(cx.listener(Self::on_menu_choose))
            .on_action(cx.listener(Self::on_menu_close))
            .on_action(cx.listener(Self::on_dismiss))
            .on_drag(dragged, |dragged, _, window, cx| {
                drops::start(dragged, window, cx)
            })
            .on_drop(cx.listener(Self::on_element_drop))
            .on_drop(cx.listener(Self::on_files_drop))
            .w_full()
            .child(element);
        let origin = self.model.read(cx).origin();
        let model = self.model.read(cx);
        let menu = model
            .menu()
            .map(|menu| menu_view::overlay(menu, model.menu_scroll(), origin, &self.model));
        let frame = frame.children(menu);
        match self.sizing {
            Sizing::Fill => frame.h_full(),
            Sizing::ContentHeight => frame,
        }
    }
}
