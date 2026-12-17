//! The document model: the engine document, the stylesheets it was given, and the presenter that
//! keeps its last frame.

use std::sync::Arc;
use std::time::Instant;

use gpui::{Context, EventEmitter};

use crate::adapters::secondary::engine::{EngineDocument, EngineError, EngineOptions};
use crate::application::build_display_list::BuildListError;
use crate::application::present_frame::{Frame, FrameInput, PresentStats, Presenter};
use crate::domain::geometry::Point;
use crate::domain::ids::NodeId;
use crate::domain::viewport::MediaFeatures;
use std::time::Duration;

use super::DocumentEvent;
use super::events::{DomEventKind, Handler, Handlers};

mod controls;
mod drag;
mod field;
mod focus;
mod form_state;
mod menu;
mod observe;
mod pointer;
mod select;
mod suggest;
mod view;

pub(super) use drag::Drag;
pub(super) use field::Editing;
pub(super) use focus::Focus;
pub use menu::{Menu, MenuOption};
pub(super) use observe::Observers;
pub use observe::{IntersectionEntry, IntersectionOptions, ObserverId};
pub(super) use pointer::Pointer;

/// How long a scroll has to be still before the container it is in comes to rest on a snap
/// position.
const SCROLL_IDLE: Duration = Duration::from_millis(120);

/// The engine document behind an [`HtmlDocument`](super::HtmlDocument), in its own entity so a
/// [`DocumentHandle`](super::DocumentHandle) can read and edit it without the view.
pub struct DocumentModel {
    engine: EngineDocument,
    options: EngineOptions,
    stylesheets: Vec<String>,
    /// The `<style>` element of each stylesheet, in the same order.
    sheet_nodes: Vec<crate::domain::ids::NodeId>,
    presenter: Presenter,
    /// Changed by every edit, so the presenter knows the last frame is stale.
    revision: u64,
    /// When the first frame was asked for, on GPUI's clock (which tests advance by hand).
    epoch: Option<Instant>,
    /// When the last scroll has been still long enough for the container it is in to come to
    /// rest on a snap position.
    settle_at: Option<Instant>,
    pointer: Pointer,
    focus: Focus,
    drag: Drag,
    editing: Editing,
    /// The open `<select>` menu, or an input's `<datalist>` suggestions.
    menu: Option<Menu>,
    /// The open menu's scroll position, so the arrow keys can bring their option into view.
    menu_scroll: gpui::ScrollHandle,
    /// The revision the `<select>` labels were last brought up to date at.
    labels_synced: Option<u64>,
    /// Failures found outside a call that can return them, reported on the next frame.
    failures: Vec<String>,
    /// Events to deliver after the frame: `change` from a blur, and the like.
    pending: Vec<(Handler, super::events::DomEvent)>,
    observers: Observers,
    handlers: Handlers,
    /// The native views mounted in `<gpui-view>` slots, by slot name.
    slots: std::collections::HashMap<crate::domain::slot::SlotName, gpui::AnyView>,
    /// The slots the template filled, which it empties when it no longer has them.
    template_slots: Vec<crate::domain::slot::SlotName>,
    /// The drag areas of the frame they were read for (see `drag_areas`).
    drag_regions: Option<(Arc<Frame>, Vec<crate::domain::geometry::Rect>)>,
    /// The drag areas registered with the window at the last paint, in window coordinates.
    painted_drag: Vec<gpui::Bounds<gpui::Pixels>>,
    /// Where the top layer starts in the frame it was found for (see `top_layer`).
    top_split: Option<(Arc<Frame>, Option<usize>)>,
    /// Where the document was painted last, in window pixels.
    origin: gpui::Point<gpui::Pixels>,
    /// What the last presented frame's resolve and build cost, as the engine measured them.
    ///
    /// The paint layers are counted by the painter, which owns them.
    present_cost: crate::domain::frame_cost::LayerCost,
    /// Shift was held on the last key press in the window.
    shift: bool,
}

impl EventEmitter<DocumentEvent> for DocumentModel {}

impl std::fmt::Debug for DocumentModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DocumentModel")
            .field("revision", &self.revision)
            .field("stats", &self.presenter.stats())
            .finish_non_exhaustive()
    }
}

fn parse(
    html: &str,
    stylesheets: &[String],
    options: &EngineOptions,
) -> Result<(EngineDocument, Vec<crate::domain::ids::NodeId>), EngineError> {
    // The document's own doctype decides the mode it is laid out by, so the source is passed
    // on as it was written.
    let mut engine = EngineDocument::from_html(html, options.clone())?;
    let mut nodes = Vec::with_capacity(stylesheets.len());
    for css in stylesheets {
        nodes.push(engine.add_stylesheet(css)?);
    }
    Ok((engine, nodes))
}

impl DocumentModel {
    /// Sets whether the quirks-mode rules that fill the viewport apply to this document.
    ///
    /// See [`EngineDocument::set_quirks_fills_viewport`](crate::adapters::secondary::engine::EngineDocument::set_quirks_fills_viewport).
    #[cfg(feature = "quirks-mode")]
    pub(super) fn set_quirks_fills_viewport(&mut self, fills: bool) {
        self.engine.set_quirks_fills_viewport(fills);
    }

    /// Parses `html` and adds `css` (when not empty) as an author stylesheet.
    pub(super) fn new(html: &str, css: &str, options: EngineOptions) -> Result<Self, EngineError> {
        let stylesheets: Vec<String> = if css.is_empty() {
            Vec::new()
        } else {
            vec![css.to_owned()]
        };
        let (engine, sheet_nodes) = parse(html, &stylesheets, &options)?;
        Ok(Self {
            engine,
            options,
            stylesheets,
            sheet_nodes,
            presenter: Presenter::default(),
            revision: 0,
            epoch: None,
            settle_at: None,
            pointer: Pointer::default(),
            focus: Focus::default(),
            drag: Drag::default(),
            editing: Editing::default(),
            menu: None,
            menu_scroll: gpui::ScrollHandle::new(),
            labels_synced: None,
            failures: Vec::new(),
            pending: Vec::new(),
            observers: Observers::default(),
            origin: gpui::Point::default(),
            present_cost: crate::domain::frame_cost::LayerCost::default(),
            shift: false,
            handlers: Handlers::default(),
            slots: std::collections::HashMap::new(),
            template_slots: Vec::new(),
            drag_regions: None,
            painted_drag: Vec::new(),
            top_split: None,
        })
    }

    /// The engine document.
    pub(super) const fn engine(&self) -> &EngineDocument {
        &self.engine
    }

    /// Runs `f` on the engine document and marks the last frame stale.
    pub(super) fn edit<R>(
        &mut self,
        cx: &mut Context<'_, Self>,
        f: impl FnOnce(&mut EngineDocument) -> R,
    ) -> R {
        let result = f(&mut self.engine);
        self.revision = self.revision.wrapping_add(1);
        cx.notify();
        result
    }

    /// Replaces the document, keeping the stylesheets added so far.
    pub(super) fn set_html(
        &mut self,
        html: &str,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), EngineError> {
        (self.engine, self.sheet_nodes) = parse(html, &self.stylesheets, &self.options)?;
        self.presenter.reset();
        self.revision = self.revision.wrapping_add(1);
        cx.notify();
        Ok(())
    }

    /// Removes `class` from `node`, flushes the styles, and adds it back, so that an
    /// animation the class starts runs again from the beginning.
    ///
    /// # Errors
    ///
    /// Returns the [`EngineError`] of the class change or of the flush.
    pub(super) fn restart_class(
        &mut self,
        node: NodeId,
        class: &str,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), EngineError> {
        let now = cx.background_executor().now();
        let epoch = *self.epoch.get_or_insert(now);
        let now_seconds = now.saturating_duration_since(epoch).as_secs_f64();
        self.edit(cx, |engine| {
            engine.remove_class(node, class)?;
            engine.flush_styles(now_seconds)?;
            engine.add_class(node, class)?;
            Ok(())
        })
    }

    /// Adds an author stylesheet after the others, and keeps it for [`set_html`](Self::set_html).
    pub(super) fn add_stylesheet(
        &mut self,
        css: &str,
        cx: &mut Context<'_, Self>,
    ) -> Result<usize, EngineError> {
        let node = self.edit(cx, |engine| engine.add_stylesheet(css))?;
        self.stylesheets.push(css.to_owned());
        self.sheet_nodes.push(node);
        Ok(self.stylesheets.len() - 1)
    }

    /// Replaces the text of the stylesheet `index` returned by
    /// [`add_stylesheet`](Self::add_stylesheet), keeping the document and its state.
    #[cfg(feature = "hot-reload")]
    pub(super) fn replace_stylesheet(
        &mut self,
        index: usize,
        css: &str,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), EngineError> {
        let Some(&node) = self.sheet_nodes.get(index) else {
            return Err(EngineError::NodeNotFound(crate::domain::ids::NodeId(0)));
        };
        self.edit(cx, |engine| engine.set_text(node, css))?;
        if let Some(sheet) = self.stylesheets.get_mut(index) {
            css.clone_into(sheet);
        }
        Ok(())
    }

    /// The frame for `media`: the last one when nothing changed. A failure is reported as an
    /// event and the last good frame, if any, is returned.
    pub(super) fn frame(
        &mut self,
        media: MediaFeatures,
        cx: &mut Context<'_, Self>,
    ) -> Option<Arc<Frame>> {
        self.sync_select_labels();
        for failure in std::mem::take(&mut self.failures) {
            cx.emit(DocumentEvent::Failed(failure));
        }
        let now = cx.background_executor().now();
        let epoch = *self.epoch.get_or_insert(now);
        let input = FrameInput {
            media,
            now_seconds: now.saturating_duration_since(epoch).as_secs_f64(),
            revision: self.revision,
        };
        let before = self.presenter.stats().builds;
        let result = self.presenter.present(&mut self.engine, input);
        let built = self.presenter.stats().builds != before;
        // A container that snaps comes to rest once the scroll has been still long enough.
        // The scroll that takes it there is animated, so the engine's offset follows the
        // animation and not the position it is heading for.
        if self.settle_at.is_some_and(|at| now >= at) {
            self.settle_at = None;
            if self.presenter.settle(input.now_seconds).is_some() {
                cx.notify();
            }
        }
        if let Some((node, offset)) = self.presenter.settling_offset(input.now_seconds) {
            self.sync_offset(node, offset, cx);
        }
        // The engine counts what its resolve and build cost; the paint layers are counted by
        // the painter, which owns them.
        self.present_cost = self.engine.take_layer_cost();
        match result {
            Ok(frame) => {
                if built {
                    self.report_loads(cx);
                    self.observe();
                    cx.emit(DocumentEvent::Presented {
                        revision: frame.revision,
                    });
                }
                Some(frame)
            }
            Err(error) => {
                cx.emit(DocumentEvent::Failed(match error {
                    BuildListError::Source(e) => e.to_string(),
                    BuildListError::Invalid(e) => e.to_string(),
                }));
                self.presenter.current()
            }
        }
    }

    fn report_loads(&self, cx: &mut Context<'_, Self>) {
        for error in self.engine.take_resource_errors() {
            cx.emit(DocumentEvent::ResourceFailed(error));
        }
    }

    /// Scrolls what is under `point` (document CSS pixels) by `by` without a resolve or a
    /// display list build, and keeps the engine's offset in step for hit testing and the next
    /// build. Returns false when nothing could scroll, so the event can go elsewhere.
    pub(super) fn scroll(&mut self, point: Point, by: Point, cx: &mut Context<'_, Self>) -> bool {
        let Some((moved, node)) = self.presenter.scroll(point, by) else {
            return false;
        };
        self.scrolled(moved, node, cx);
        true
    }

    /// Scrolls the container of `node` to `to`, in CSS pixels from the start of its content.
    ///
    /// This is an absolute scroll, the way `scrollTo` is: the container goes to the place, and
    /// a container that snaps takes the position nearest to it.
    pub(super) fn scroll_to(
        &mut self,
        node: crate::domain::ids::NodeId,
        to: Point,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some((moved, owner)) = self.presenter.scroll_to(node, to) else {
            return false;
        };
        self.scrolled(moved, owner, cx);
        true
    }

    /// Scrolls the container under the pointer to its start or to its end, as Home and End do.
    ///
    /// This is an absolute scroll: the container goes to the place, and a container that snaps
    /// takes the position nearest to it.
    pub(super) fn scroll_to_edge(&mut self, end: bool, cx: &mut Context<'_, Self>) -> bool {
        let Some((moved, owner)) = self.presenter.scroll_to_edge(self.pointer_at(), end) else {
            return false;
        };
        self.scrolled(moved, owner, cx);
        true
    }

    /// Tells the engine a frame moved, and schedules a repaint and the observers.
    pub(super) fn scrolled(
        &mut self,
        moved: crate::domain::scroll::Scrolled,
        node: crate::domain::ids::NodeId,
        cx: &mut Context<'_, Self>,
    ) {
        self.sync_offset(node, moved.to, cx);
        // The scroll has to be still before the container comes to rest on a snap position. A
        // document that does not snap needs no timer, and asks for no extra frames.
        if self.presenter.snaps() {
            self.settle_at = Some(cx.background_executor().now() + SCROLL_IDLE);
        }
        // Scroll-linked animations and elements placed against an anchor follow the offset, so
        // the moved frame is not enough.
        if self.engine.has_scroll_driven_animations() || self.engine.has_anchored() {
            self.revision = self.revision.wrapping_add(1);
        }
        self.observe();
        cx.notify();
    }

    /// Tells the engine where a frame is scrolled to, so its layout follows the offset.
    fn sync_offset(
        &mut self,
        node: crate::domain::ids::NodeId,
        to: Point,
        cx: &mut Context<'_, Self>,
    ) {
        let synced = if self.engine.root() == Some(node) {
            self.engine.scroll_viewport_to(to).map(drop)
        } else {
            self.engine.scroll_to(node, to).map(drop)
        };
        if let Err(error) = synced {
            cx.emit(DocumentEvent::Failed(error.to_string()));
        }
    }

    /// The height of the document laid out for `media`, in CSS pixels.
    pub(super) fn content_height(
        &mut self,
        media: MediaFeatures,
        cx: &mut Context<'_, Self>,
    ) -> f32 {
        if self.frame(media, cx).is_none() {
            return 0.0;
        }
        self.engine
            .root()
            .and_then(|root| self.engine.rect_of(root).ok())
            .map_or(0.0, |rect| rect.size.height.0.max(0.0))
    }

    /// Adds a handler for events of `kind` on elements that match `selector`.
    /// Queues events to deliver after the frame.
    pub(super) fn queue(&mut self, events: Vec<(Handler, super::events::DomEvent)>) {
        self.pending.extend(events);
    }

    /// The events waiting to be delivered.
    pub(super) fn take_events(&mut self) -> Vec<(Handler, super::events::DomEvent)> {
        std::mem::take(&mut self.pending)
    }

    pub(super) fn add_handler(
        &mut self,
        kind: DomEventKind,
        selector: &str,
        handler: Handler,
    ) -> Result<(), EngineError> {
        self.engine.query_selector(selector)?;
        self.handlers.add(kind, selector.to_owned(), handler);
        Ok(())
    }

    /// Replaces the handlers a template put on single elements.
    pub(super) fn set_node_handlers(
        &mut self,
        handlers: Vec<(DomEventKind, crate::domain::ids::NodeId, Handler)>,
    ) {
        self.handlers.set_node_handlers(handlers);
    }

    /// Records whether Shift was held on the last key press.
    pub(super) const fn set_shift(&mut self, shift: bool) {
        self.shift = shift;
    }

    /// Whether Shift was held on the last key press.
    pub(super) const fn shift(&self) -> bool {
        self.shift
    }

    /// Where the document was painted last, in window pixels.
    pub(super) const fn set_origin(&mut self, origin: gpui::Point<gpui::Pixels>) {
        self.origin = origin;
    }

    /// Where the document was painted last.
    pub(super) const fn origin(&self) -> gpui::Point<gpui::Pixels> {
        self.origin
    }

    /// Where the pointer was last.
    pub(super) const fn pointer_at(&self) -> Point {
        self.pointer.at
    }

    /// The cursor the element under the pointer asks for.
    pub(super) const fn cursor(&self) -> gpui::CursorStyle {
        self.pointer.cursor
    }

    /// The frame presented last.
    pub(super) fn current(&self) -> Option<Arc<Frame>> {
        self.presenter.current()
    }

    /// True while an animation runs or a resource is still to be taken in.
    pub(super) const fn wants_frame(&self) -> bool {
        self.presenter.wants_frame() || self.settle_at.is_some()
    }

    /// Work done so far.
    pub(super) const fn stats(&self) -> PresentStats {
        self.presenter.stats()
    }

    /// What the last presented frame's resolve and build cost.
    pub(super) const fn present_cost(&self) -> crate::domain::frame_cost::LayerCost {
        self.present_cost
    }
}

impl DocumentModel {
    /// Mounts `view` in the slots named `name`, replacing the view mounted there before.
    pub(super) fn mount_view(&mut self, name: crate::domain::slot::SlotName, view: gpui::AnyView) {
        self.slots.insert(name, view);
    }

    /// Takes the view out of the slots named `name`.
    pub(super) fn unmount_view(
        &mut self,
        name: &crate::domain::slot::SlotName,
    ) -> Option<gpui::AnyView> {
        self.slots.remove(name)
    }

    /// The mounted views, by slot name.
    pub(super) const fn slot_views(
        &self,
    ) -> &std::collections::HashMap<crate::domain::slot::SlotName, gpui::AnyView> {
        &self.slots
    }

    /// Mounts the views a template put in slots, and takes out the ones a previous evaluation
    /// put in slots it no longer has.
    pub(super) fn set_template_views(
        &mut self,
        views: Vec<(crate::domain::slot::SlotName, gpui::AnyView)>,
    ) {
        let names: Vec<_> = views.iter().map(|(name, _)| name.clone()).collect();
        for gone in std::mem::take(&mut self.template_slots) {
            if !names.contains(&gone) {
                self.slots.remove(&gone);
            }
        }
        self.slots.extend(views);
        self.template_slots = names;
    }
}

impl DocumentModel {
    /// The areas of `frame` that drag the window (`app-region`), read once per frame.
    pub(super) fn drag_areas(&mut self, frame: &Arc<Frame>) -> Vec<crate::domain::geometry::Rect> {
        if let Some((seen, areas)) = &self.drag_regions
            && Arc::ptr_eq(seen, frame)
        {
            return areas.clone();
        }
        // A document whose regions cannot be read has none; it still renders.
        let regions = self.engine.app_regions().unwrap_or_default();
        let areas = crate::domain::window::drag_areas(&regions);
        self.drag_regions = Some((Arc::clone(frame), areas.clone()));
        areas
    }

    /// Records the drag areas registered with the window.
    pub(super) fn set_painted_drag(&mut self, areas: Vec<gpui::Bounds<gpui::Pixels>>) {
        self.painted_drag = areas;
    }

    /// The drag areas registered with the window at the last paint.
    pub(super) fn painted_drag(&self) -> &[gpui::Bounds<gpui::Pixels>] {
        &self.painted_drag
    }
}

impl DocumentModel {
    /// Where the top layer starts in `frame`'s flat list, found once per frame.
    pub(super) fn top_split(&mut self, frame: &Arc<Frame>) -> Option<usize> {
        if let Some((seen, split)) = &self.top_split
            && Arc::ptr_eq(seen, frame)
        {
            return *split;
        }
        let split = super::top_layer::split(frame, &self.engine.top_layer_nodes());
        self.top_split = Some((Arc::clone(frame), split));
        split
    }
}
