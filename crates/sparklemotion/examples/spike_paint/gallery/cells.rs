//! One painter per gallery cell. Each calls public `Window` paint methods only.

use gpui::{
    App, Background, BorderStyle, Bounds, BoxShadow, ColorSpace, ContentMask, Corners, Edges, Hsla,
    PathBuilder, Pixels, Point, Radians, ScaledPixels, SharedString, TextAlign, TextRun,
    TransformationMatrix, Window, checkerboard, fill, font, hsla, linear_color_stop,
    linear_gradient, outline, pattern_slash, point, px, quad, rgb, size,
};

use super::super::error::SpikeError;
use super::super::glyphs::FAMILY;
use super::super::session::Session;

const TRIANGLE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 2 L22 22 L12 17 L2 22 Z"/></svg>"#;

fn inset(bounds: Bounds<Pixels>, by: f32) -> Bounds<Pixels> {
    bounds.dilate(px(-by))
}

fn center(bounds: Bounds<Pixels>) -> Point<Pixels> {
    bounds.center()
}

/// Window background.
pub(super) fn background(window: &mut Window, bounds: Bounds<Pixels>) {
    window.paint_quad(fill(bounds, rgb(0x0f_1117)));
}

/// Per-corner radii with a border.
pub(super) fn quad_radii(window: &mut Window, bounds: Bounds<Pixels>) {
    window.paint_quad(quad(
        inset(bounds, 8.0),
        Corners {
            top_left: px(32.0),
            top_right: px(4.0),
            bottom_right: px(32.0),
            bottom_left: px(4.0),
        },
        rgb(0x2a_3a5c),
        Edges {
            top: px(4.0),
            right: px(1.0),
            bottom: px(4.0),
            left: px(1.0),
        },
        rgb(0xe0_a040),
        BorderStyle::Solid,
    ));
}

/// Dashed border.
pub(super) fn quad_dashed(window: &mut Window, bounds: Bounds<Pixels>) {
    let mut dashed = outline(inset(bounds, 8.0), rgb(0x80_d0a0), BorderStyle::Dashed);
    dashed.corner_radii = Corners::all(px(14.0));
    dashed.border_widths = Edges::all(px(3.0));
    window.paint_quad(dashed);
}

/// Several drop shadows plus an inset shadow on one box.
pub(super) fn shadows(window: &mut Window, bounds: Bounds<Pixels>) {
    let body = inset(bounds, 26.0);
    let radii = Corners::all(px(12.0));
    let shadow = |color: Hsla, x: f32, y: f32, blur: f32, spread: f32, inset: bool| BoxShadow {
        color,
        offset: point(px(x), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset,
    };
    let layers = [
        shadow(hsla(0.6, 0.9, 0.55, 0.7), 0.0, 10.0, 18.0, 0.0, false),
        shadow(hsla(0.9, 0.9, 0.6, 0.6), 8.0, -4.0, 6.0, 2.0, false),
        shadow(hsla(0.0, 0.0, 0.0, 0.8), 0.0, 2.0, 2.0, 0.0, false),
        shadow(hsla(0.0, 0.0, 1.0, 0.5), 0.0, 6.0, 10.0, 0.0, true),
    ];
    window.paint_drop_shadows(body, radii, &layers);
    window.paint_quad(fill(body, rgb(0x30_3648)).corner_radii(radii));
    window.paint_inset_shadows(body, radii, &layers);
}

/// Two-stop linear gradient, optionally interpolated in Oklab.
pub(super) fn gradient(window: &mut Window, bounds: Bounds<Pixels>, t: f32, oklab: bool) {
    let mut background: Background = linear_gradient(
        (t * 40.0) % 360.0,
        linear_color_stop(rgb(0xff_2d55), 0.0),
        linear_color_stop(rgb(0x00_c8ff), 1.0),
    );
    if oklab {
        background = background.color_space(ColorSpace::Oklab);
    }
    window.paint_quad(fill(inset(bounds, 8.0), background).corner_radii(Corners::all(px(10.0))));
}

/// The two built-in repeating patterns.
pub(super) fn patterns(window: &mut Window, bounds: Bounds<Pixels>) {
    let half = bounds.size.width / 2.0;
    let left = Bounds::new(bounds.origin, size(half - px(4.0), bounds.size.height));
    let right = Bounds::new(
        point(bounds.origin.x + half + px(4.0), bounds.origin.y),
        size(half - px(4.0), bounds.size.height),
    );
    window.paint_quad(fill(left, pattern_slash(rgb(0xf5_c542), 2.0, 6.0)));
    window.paint_quad(fill(right, checkerboard(rgb(0x7e_e787), 12.0)));
}

fn star(center: Point<Pixels>, outer: f32, inner: f32) -> gpui::Result<gpui::Path> {
    let mut builder = PathBuilder::fill();
    for i in 0..10 {
        let angle = std::f32::consts::PI * (i as f32) / 5.0 - std::f32::consts::FRAC_PI_2;
        let radius = if i % 2 == 0 { outer } else { inner };
        let p = point(
            center.x + px(radius * angle.cos()),
            center.y + px(radius * angle.sin()),
        );
        if i == 0 {
            builder.move_to(p);
        } else {
            builder.line_to(p);
        }
    }
    builder.close();
    builder.build()
}

/// A tessellated path filled with a gradient `Background`.
pub(super) fn path_gradient(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    t: f32,
) -> gpui::Result<()> {
    let path = star(center(bounds), 60.0, 26.0)?;
    let background = linear_gradient(
        (t * 60.0) % 360.0,
        linear_color_stop(rgb(0xff_e259), 0.0),
        linear_color_stop(rgb(0xff_5b3a), 1.0),
    );
    window.paint_path(path, background);
    Ok(())
}

/// Dashed stroke along an arc.
pub(super) fn path_stroke(window: &mut Window, bounds: Bounds<Pixels>) -> gpui::Result<()> {
    let mut builder = PathBuilder::stroke(px(4.0)).dash_array(&[px(10.0), px(6.0)]);
    let c = center(bounds);
    builder.move_to(point(c.x - px(80.0), c.y + px(20.0)));
    builder.curve_to(
        point(c.x + px(80.0), c.y + px(20.0)),
        point(c.x, c.y - px(70.0)),
    );
    window.paint_path(builder.build()?, rgb(0x6c_b6ff));
    Ok(())
}

/// A circle path clipped by `with_content_mask`. Only rectangles exist.
pub(super) fn rect_mask(window: &mut Window, bounds: Bounds<Pixels>) -> gpui::Result<()> {
    let c = center(bounds);
    let radius = px(55.0);
    let circle = || -> gpui::Result<gpui::Path> {
        let mut builder = PathBuilder::fill();
        builder.move_to(point(c.x + radius, c.y));
        builder.arc_to(
            point(radius, radius),
            px(0.0),
            false,
            false,
            point(c.x - radius, c.y),
        );
        builder.arc_to(
            point(radius, radius),
            px(0.0),
            false,
            false,
            point(c.x + radius, c.y),
        );
        builder.close();
        builder.build()
    };
    let mut ghost = PathBuilder::stroke(px(1.0));
    ghost.add_polygon(
        &[
            point(c.x - radius, c.y - radius),
            point(c.x + radius, c.y - radius),
            point(c.x + radius, c.y + radius),
            point(c.x - radius, c.y + radius),
        ],
        true,
    );
    window.paint_path(ghost.build()?, hsla(0.0, 0.0, 1.0, 0.3));
    let mask = ContentMask {
        bounds: Bounds::new(
            point(c.x - radius, c.y - radius * 0.3),
            size(radius * 2.0, radius * 1.3),
        ),
    };
    window.with_content_mask(Some(mask), |window| -> gpui::Result<()> {
        window.paint_path(circle()?, rgb(0x9b_5de5));
        Ok(())
    })
}

/// A glyph-shaped svg drawn with a rotation. `paint_svg` is the one public
/// painter that takes a `TransformationMatrix`.
pub(super) fn svg_rotation(
    window: &mut Window,
    cx: &App,
    bounds: Bounds<Pixels>,
    t: f32,
) -> gpui::Result<()> {
    let scale = window.scale_factor();
    let c = center(bounds);
    let device = |value: Pixels| ScaledPixels(f32::from(value) * scale);
    let pivot = point(device(c.x), device(c.y));
    let back = point(ScaledPixels(-pivot.x.0), ScaledPixels(-pivot.y.0));
    let matrix = TransformationMatrix::unit()
        .translate(pivot)
        .rotate(Radians(t))
        .translate(back);
    let target = Bounds::from_corners(
        point(c.x - px(48.0), c.y - px(48.0)),
        point(c.x + px(48.0), c.y + px(48.0)),
    );
    window.paint_svg(
        target,
        SharedString::from("spike_paint/triangle.svg"),
        Some(TRIANGLE_SVG),
        matrix,
        rgb(0x4d_f0b0).into(),
        cx,
    )
}

/// Glyphs painted from externally shaped ids, and GPUI's own shaping below.
pub(super) fn text(
    session: &mut Session,
    window: &mut Window,
    cx: &mut App,
    bounds: Bounds<Pixels>,
) -> gpui::Result<()> {
    let Some(text) = session.text.as_ref() else {
        return Ok(());
    };
    let white = hsla(0.0, 0.0, 0.95, 1.0);
    let first = point(bounds.origin.x + px(4.0), bounds.origin.y + px(30.0));
    text.headline.paint(window, text.font_id, first, white)?;

    let line_text = SharedString::from("GPUI shape_line, same font");
    let runs = [TextRun {
        len: line_text.len(),
        font: font(FAMILY),
        color: rgb(0xa0_a8c0).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }];
    let line = window
        .text_system()
        .shape_line(line_text, px(14.0), &runs, None);
    line.paint(
        point(bounds.origin.x + px(4.0), bounds.origin.y + px(56.0)),
        px(18.0),
        TextAlign::Left,
        None,
        window,
        cx,
    )?;

    let font_id = text.font_id;
    let comparison = (!session.glyph_check_done)
        .then(|| super::super::glyphs::compare_with_gpui(window, &text.headline));
    if let Some(comparison) = comparison {
        session.glyph_check_done = true;
        println!(
            "[glyphs] resolved_font={:?} same_font_as_gpui_run={} ids_agree={} max_pos_delta_px={:.3}\n[glyphs] external_ids={:?}\n[glyphs] gpui_ids    ={:?}",
            comparison.resolved_font,
            comparison.gpui_font_matches_run,
            comparison.ids_agree(),
            comparison.max_position_delta,
            comparison.external_ids,
            comparison.gpui_ids,
        );
        if comparison.resolved_font != font_id {
            return Err(SpikeError("font id changed after setup".into()).into());
        }
    }
    Ok(())
}

/// Nested `paint_layer` calls. A later layer draws above everything in an
/// earlier one, whatever order the primitives were inserted in.
pub(super) fn layers(window: &mut Window, bounds: Bounds<Pixels>) {
    let base = inset(bounds, 14.0);
    let top = Bounds::new(
        point(base.origin.x + px(40.0), base.origin.y + px(24.0)),
        size(px(110.0), px(70.0)),
    );
    window.paint_layer(|window| {
        window.paint_quad(fill(top, rgb(0xff_6b6b)).corner_radii(Corners::all(px(10.0))));
    });
    window.paint_quad(fill(base, rgb(0x3b_6fd9)).corner_radii(Corners::all(px(10.0))));
}

/// Tints when the mouse is over the element's prepaint hitbox.
pub(super) fn hit_indicator(window: &mut Window, bounds: Bounds<Pixels>, hovered: bool) {
    let color = if hovered {
        rgb(0x2e_c27e)
    } else {
        rgb(0x44_4a5e)
    };
    window.paint_quad(fill(inset(bounds, 8.0), color).corner_radii(Corners::all(px(10.0))));
}

/// Two overlapping opaque quads.
pub(super) fn opacity_probe(window: &mut Window, bounds: Bounds<Pixels>) {
    let a = Bounds::new(
        point(bounds.origin.x + px(10.0), bounds.origin.y + px(10.0)),
        size(px(120.0), px(90.0)),
    );
    let b = Bounds::new(
        point(bounds.origin.x + px(80.0), bounds.origin.y + px(30.0)),
        size(px(120.0), px(90.0)),
    );
    window.paint_quad(fill(a, rgb(0xff_3b30)));
    window.paint_quad(fill(b, rgb(0x00_7aff)));
}
