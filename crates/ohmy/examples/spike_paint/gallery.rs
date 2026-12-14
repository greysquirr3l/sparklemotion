//! The gallery: one cell per paint primitive, laid out on a fixed grid.

#[path = "gallery/cells.rs"]
mod cells;

use gpui::{App, Bounds, Pixels, Point, Window, hsla, point, px, size};

use super::session::Session;

/// Logical window size the grid is designed for.
pub(super) const WINDOW_WIDTH: f32 = 1060.0;
/// See [`WINDOW_WIDTH`].
pub(super) const WINDOW_HEIGHT: f32 = 760.0;

const COLUMNS: usize = 4;
const CELL_WIDTH: f32 = 240.0;
const CELL_HEIGHT: f32 = 160.0;
const GAP: f32 = 12.0;
const MARGIN: f32 = 16.0;
const LABEL_HEIGHT: f32 = 22.0;
/// Grid position of the cell that hosts the opacity probe.
const PROBE_CELL: usize = 15;

/// Cell captions, in grid order.
pub(super) const LABELS: [&str; 16] = [
    "quad: radii, border",
    "quad: dashed border",
    "3 drop + 1 inset shadow",
    "linear gradient, sRGB",
    "linear gradient, Oklab",
    "pattern_slash, checker",
    "path fill, gradient",
    "path stroke, dashed",
    "rect mask over a circle",
    "raster: paint_image",
    "surface: paint_surface",
    "svg + TransformationMatrix",
    "paint_glyph text",
    "paint_layer order",
    "prepaint hitbox hover",
    "opacity 0.5 over custom el.",
];

fn cell_origin(index: usize) -> Point<Pixels> {
    let column = (index % COLUMNS) as f32;
    let row = (index / COLUMNS) as f32;
    point(
        px(MARGIN + column * (CELL_WIDTH + GAP)),
        px(MARGIN + row * (CELL_HEIGHT + GAP)),
    )
}

/// Drawing area of a cell, below its caption, relative to the element origin.
fn content_bounds(index: usize) -> Bounds<Pixels> {
    let origin = cell_origin(index);
    Bounds::new(
        point(origin.x, origin.y + px(LABEL_HEIGHT)),
        size(px(CELL_WIDTH), px(CELL_HEIGHT - LABEL_HEIGHT)),
    )
}

/// Where the root view places the opacity probe: left, top, width, height.
pub(super) fn probe_rect() -> (Pixels, Pixels, Pixels, Pixels) {
    let content = content_bounds(PROBE_CELL);
    (
        content.origin.x,
        content.origin.y,
        content.size.width,
        content.size.height,
    )
}

/// A 256x256 logical square in the middle of `bounds`, for the measurement modes.
pub(super) fn centered_panel(bounds: Bounds<Pixels>) -> Bounds<Pixels> {
    let side = px(256.0);
    Bounds::new(
        point(
            bounds.origin.x + (bounds.size.width - side) / 2.0,
            bounds.origin.y + (bounds.size.height - side) / 2.0,
        ),
        size(side, side),
    )
}

/// Paints two opaque overlapping quads. Under a parent with `opacity(0.5)`
/// each primitive is faded on its own, so the overlap stays visible.
pub(super) fn paint_opacity_probe(window: &mut Window, bounds: Bounds<Pixels>) {
    cells::opacity_probe(window, bounds);
}

/// Paints every cell. Errors are recorded on the session, not raised.
pub(super) fn paint(
    session: &mut Session,
    window: &mut Window,
    cx: &mut App,
    bounds: Bounds<Pixels>,
    t: f32,
    hovered: bool,
) {
    let offset = bounds.origin;
    let at = |index: usize| {
        let mut content = content_bounds(index);
        content.origin += offset;
        content
    };

    cells::background(window, bounds);
    if let Some(text) = session.text.take() {
        for (index, label) in text.labels.iter().enumerate() {
            let origin = cell_origin(index) + offset;
            let baseline = point(origin.x, origin.y + px(15.0));
            let result = label.paint(window, text.font_id, baseline, hsla(0.0, 0.0, 0.85, 1.0));
            session.note("label", result);
        }
        session.text = Some(text);
    }

    cells::quad_radii(window, at(0));
    cells::quad_dashed(window, at(1));
    cells::shadows(window, at(2));
    cells::gradient(window, at(3), t, false);
    cells::gradient(window, at(4), t, true);
    cells::patterns(window, at(5));
    cells::layers(window, at(13));
    let results = [
        ("path gradient", cells::path_gradient(window, at(6), t)),
        ("path stroke", cells::path_stroke(window, at(7))),
        ("mask", cells::rect_mask(window, at(8))),
        ("svg", cells::svg_rotation(window, cx, at(11), t)),
    ];
    for (what, result) in results {
        session.note(what, result);
    }

    paint_raster_and_surface(session, window, &at, t);

    let text_result = cells::text(session, window, cx, at(12));
    session.note("text", text_result);
    cells::hit_indicator(window, at(14), hovered);
}

fn paint_raster_and_surface(
    session: &mut Session,
    window: &mut Window,
    at: &dyn Fn(usize) -> Bounds<Pixels>,
    t: f32,
) {
    let panel = |index: usize| {
        let cell = at(index);
        let side = cell.size.height.min(cell.size.width);
        Bounds::new(
            point(
                cell.origin.x + (cell.size.width - side) / 2.0,
                cell.origin.y,
            ),
            size(side, side),
        )
    };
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
    let raster_result = raster.paint(window, panel(9), t, stats);
    let surface_result = surface.as_mut().map_or(Ok(()), |surface| {
        let filled = surface.fill(raster.canvas());
        surface.paint(window, panel(10));
        filled.map_err(Into::into)
    });
    session.note("raster", raster_result);
    session.note("surface", surface_result);
}
