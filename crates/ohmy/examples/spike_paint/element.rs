//! The custom `gpui::Element`.
//!
//! It implements the trait directly. There is no `IntoElement` impl because
//! GPUI's blanket `impl<T: Element> IntoElement for T` already covers it.

use std::cell::RefCell;
use std::panic::Location;
use std::rc::Rc;

use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId,
    LayoutId, Pixels, Style, Window, px, relative, size,
};

use super::config::Mode;
use super::error::SpikeError;
use super::gallery;
use super::raster::{SIDE, Strategy};
use super::session::Session;

/// NV12 bytes written per surface frame: a full-size luma plane and a half-size chroma plane.
const SURFACE_BYTES: u64 = (SIDE as u64) * (SIDE as u64) * 3 / 2;

/// Which picture the element draws.
#[derive(Clone, Copy, Debug)]
pub(super) enum Kind {
    /// The gallery or one of the measurement panels, depending on the mode.
    Main,
    /// Two overlapping opaque quads, wrapped by the caller in `div().opacity(0.5)`.
    OpacityProbe,
}

/// Paints primitives straight into the scene.
#[derive(Debug)]
pub(super) struct PaintSpike {
    kind: Kind,
    session: Rc<RefCell<Session>>,
}

impl PaintSpike {
    pub(super) const fn new(kind: Kind, session: Rc<RefCell<Session>>) -> Self {
        Self { kind, session }
    }
}

impl Element for PaintSpike {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        // The measure callback only supplies a fallback size for when the
        // parent gives no definite one.
        let layout_id = window.request_measured_layout(style, |known, _available, _window, _cx| {
            size(
                known.width.unwrap_or(px(gallery::WINDOW_WIDTH)),
                known.height.unwrap_or(px(gallery::WINDOW_HEIGHT)),
            )
        });
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut session = self.session.borrow_mut();
        match self.kind {
            Kind::OpacityProbe => {
                gallery::paint_opacity_probe(window, bounds);
            }
            Kind::Main => {
                let start = session.stats.begin_frame();
                let began = *session.started.get_or_insert(start);
                let t = start.duration_since(began).as_secs_f32();
                let hovered = hitbox.is_hovered(window);
                paint_main(&mut session, window, cx, bounds, t, hovered);
                session.stats.end_frame(start);
                session.scale_factor = window.scale_factor();
                if t >= session.config.seconds {
                    session.print_report();
                    cx.quit();
                } else {
                    window.request_animation_frame();
                }
            }
        }
    }
}

fn paint_main(
    session: &mut Session,
    window: &mut Window,
    cx: &mut App,
    bounds: Bounds<Pixels>,
    t: f32,
    hovered: bool,
) {
    let mode = session.config.mode;
    match mode {
        Mode::Gallery => gallery::paint(session, window, cx, bounds, t, hovered),
        Mode::RasterLeak | Mode::RasterEvict | Mode::RasterStatic => {
            let panel = gallery::centered_panel(bounds);
            // Each field is named and not ignored: a wildcard beside the `..` is unneeded, and the
            // `..` must stay for the two fields this module cannot name.
            let Session {
                raster,
                stats,
                config: _config,
                surface: _surface,
                text: _text,
                started: _started,
                glyph_check_done: _glyph_check_done,
                scale_factor: _scale_factor,
                ..
            } = &mut *session;
            let result = raster.paint(window, panel, t, stats);
            session.note("raster", result);
        }
        Mode::Surface => {
            let panel = gallery::centered_panel(bounds);
            // Each field is named and not ignored: a wildcard beside the `..` is unneeded, and the
            // `..` must stay for the two fields this module cannot name.
            let Session {
                raster,
                surface,
                stats,
                config: _config,
                text: _text,
                started: _started,
                glyph_check_done: _glyph_check_done,
                scale_factor: _scale_factor,
                ..
            } = &mut *session;
            let outcome = match surface {
                Some(surface) => {
                    raster.canvas_mut().render(t);
                    let filled = surface.fill(raster.canvas());
                    surface.paint(window, panel);
                    stats.bytes_produced += SURFACE_BYTES;
                    filled
                }
                None => Err(SpikeError("no surface layer on this platform".into())),
            };
            if let Err(error) = outcome {
                session.note("surface", Err(error.into()));
            }
        }
    }
}

/// The strategy a raster mode maps to.
pub(super) const fn strategy_for(mode: Mode) -> Strategy {
    match mode {
        Mode::RasterLeak => Strategy::Leak,
        Mode::RasterStatic => Strategy::Static,
        Mode::Gallery | Mode::RasterEvict | Mode::Surface => Strategy::Evict,
    }
}
