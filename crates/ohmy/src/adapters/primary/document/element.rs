//! The GPUI element that lays a document out and paints its frame.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, AvailableSpace, Bounds, ContentMask, Element, ElementId, ElementInputHandler, Entity,
    FocusHandle, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, IntoElement as _,
    LayoutId, Pixels, Size, Style, Window, WindowControlArea, px, relative,
};

use crate::adapters::primary::paint::{FramePart, Painter};
use crate::application::present_frame::Frame;

use super::Sizing;
use super::input;
use super::media;
use super::model::DocumentModel;

/// Lays out and paints one document. [`HtmlDocument`](super::HtmlDocument) renders one each
/// frame; the model and the painter it holds outlive it.
pub struct DocumentElement {
    model: Entity<DocumentModel>,
    painter: Rc<RefCell<Painter>>,
    sizing: Sizing,
    focus: FocusHandle,
    view: Entity<super::HtmlDocument>,
}

impl std::fmt::Debug for DocumentElement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DocumentElement")
            .field("sizing", &self.sizing)
            .finish_non_exhaustive()
    }
}

impl DocumentElement {
    pub(super) const fn new(
        model: Entity<DocumentModel>,
        painter: Rc<RefCell<Painter>>,
        sizing: Sizing,
        focus: FocusHandle,
        view: Entity<super::HtmlDocument>,
    ) -> Self {
        Self {
            model,
            painter,
            sizing,
            focus,
            view,
        }
    }
}

/// What prepaint hands to paint.
pub struct Prepainted {
    frame: Option<Arc<Frame>>,
    hitbox: Hitbox,
    /// The views laid out at the frame's slots.
    slots: Vec<super::slots::PlacedSlot>,
    /// The areas that drag the window (`app-region: drag`).
    drag: Vec<Hitbox>,
    /// Where the top layer starts in the frame, when one is open; it is drawn deferred.
    split: Option<usize>,
    /// The top layer's hitbox, set when GPUI prepaints it.
    top: Rc<RefCell<Option<Hitbox>>>,
}

impl std::fmt::Debug for Prepainted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Prepainted")
            .field("frame", &self.frame.is_some())
            .finish_non_exhaustive()
    }
}

/// A definite width from what layout knows or offers.
fn width_of(known: Size<Option<Pixels>>, available: Size<AvailableSpace>) -> Pixels {
    known.width.unwrap_or(match available.width {
        AvailableSpace::Definite(width) => width,
        AvailableSpace::MinContent | AvailableSpace::MaxContent => px(0.0),
    })
}

impl Element for DocumentElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepainted;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        match self.sizing {
            Sizing::Fill => {
                style.size.height = relative(1.0).into();
                (window.request_layout(style, [], cx), ())
            }
            Sizing::ContentHeight => {
                let model = self.model.clone();
                let id =
                    window.request_measured_layout(style, move |known, available, window, cx| {
                        let width = width_of(known, available);
                        let height = media::for_content(width, window).map_or(0.0, |media| {
                            model.update(cx, |model, cx| model.content_height(media, cx))
                        });
                        Size {
                            width,
                            height: px(height),
                        }
                    });
                (id, ())
            }
        }
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let media = match self.sizing {
            Sizing::Fill => media::for_bounds(bounds.size, window),
            Sizing::ContentHeight => media::for_content(bounds.size.width, window),
        };
        let frame =
            media.and_then(|media| self.model.update(cx, |model, cx| model.frame(media, cx)));
        // The document's hitbox goes first, so the views' hitboxes sit above it.
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        // The views follow the layout of this very frame, so they never lag a resize.
        let views = self.model.read(cx).slot_views().clone();
        let slots = frame.as_ref().map_or_else(Vec::new, |frame| {
            super::slots::prepaint(frame, bounds.origin, bounds, &views, window, cx)
        });
        let drag = frame.as_ref().map_or_else(Vec::new, |frame| {
            let areas = self.model.update(cx, |model, _| model.drag_areas(frame));
            areas
                .iter()
                .filter_map(|rect| {
                    let area = Bounds {
                        origin: gpui::point(
                            bounds.origin.x + px(rect.origin.x.0),
                            bounds.origin.y + px(rect.origin.y.0),
                        ),
                        size: Size {
                            width: px(rect.size.width.0),
                            height: px(rect.size.height.0),
                        },
                    }
                    .intersect(&bounds);
                    (area.size.width > px(0.0) && area.size.height > px(0.0))
                        .then(|| window.insert_hitbox(area, HitboxBehavior::Normal))
                })
                .collect()
        });
        // The top layer: drawn after everything else in the window, not clipped to the document.
        let top: Rc<RefCell<Option<Hitbox>>> = Rc::default();
        let split = frame.as_ref().and_then(|frame| {
            let start = self.model.update(cx, |model, _| model.top_split(frame))?;
            let layer = super::top_layer::TopLayerElement {
                frame: Arc::clone(frame),
                start,
                origin: bounds.origin,
                painter: Rc::clone(&self.painter),
                model: self.model.clone(),
                hitbox: Rc::clone(&top),
            };
            let mut layer = layer.into_any_element();
            // GPUI prepaints a deferred element without laying it out first.
            layer.layout_as_root(gpui::AvailableSpace::min_size(), window, cx);
            window.defer_draw(layer, bounds.origin, 1, None);
            Some(start)
        });
        Prepainted {
            frame,
            hitbox,
            slots,
            drag,
            split,
            top,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepainted: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let areas = input::Areas {
            document: prepainted.hitbox.clone(),
            top_layer: Rc::clone(&prepainted.top),
        };
        input::on_scroll(window, self.model.clone(), areas.clone(), bounds.origin);
        self.model
            .update(cx, |model, _| model.set_origin(bounds.origin));
        input::on_pointer(window, &self.model, &areas, &self.focus, bounds.origin);
        // Custom titlebars: the drag areas move the window, as the system titlebar would.
        let painted: Vec<Bounds<Pixels>> = prepainted.drag.iter().map(|h| h.bounds).collect();
        for hitbox in &prepainted.drag {
            window.insert_window_control_hitbox(WindowControlArea::Drag, hitbox.clone());
        }
        self.model
            .update(cx, |model, _| model.set_painted_drag(painted));
        let cursor = self.model.read(cx).cursor();
        window.set_cursor_style(cursor, &prepainted.hitbox);
        if let Some(frame) = prepainted.frame.as_ref()
            && let Ok(mut painter) = self.painter.try_borrow_mut()
        {
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                let placed = &mut prepainted.slots;
                let (end, part) = prepainted
                    .split
                    .map_or((usize::MAX, FramePart::Whole), |at| (at, FramePart::Start));
                painter.paint_part(
                    window,
                    bounds.origin,
                    &frame.flat,
                    &frame.resources,
                    0..end,
                    part,
                    &mut |slot, window| super::slots::paint(placed, slot.node, window, cx),
                );
                if self.view.read(cx).has_scrollbars() {
                    super::scrollbars::paint(window, bounds.origin, frame.placed.spatial());
                }
            });
        }
        if self.model.read(cx).focused_field().is_some() {
            window.handle_input(
                &self.focus,
                ElementInputHandler::new(bounds, self.view.clone()),
                cx,
            );
        }
        let reports = self.model.update(cx, |model, _| model.take_observations());
        let events = self.model.update(cx, |model, _| model.take_events());
        if !reports.is_empty() || !events.is_empty() {
            // Observers and queued events run after the frame, not inside paint.
            window.defer(cx, move |window, cx| {
                for (callback, entries) in reports {
                    callback(&entries, window, cx);
                }
                super::events::deliver(events, window, cx);
            });
        }
        if self.model.read(cx).wants_frame() {
            window.request_animation_frame();
        }
    }
}
