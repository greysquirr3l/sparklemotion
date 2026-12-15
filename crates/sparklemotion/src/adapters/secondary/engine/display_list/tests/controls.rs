//! The native look of the controls the engine draws itself: a check box, a radio button
//! and a slider. The shapes are Chrome's, measured from Chrome's own rendering.

use super::support::{build, items};
use crate::domain::build_report::DisplayListBuild;
use crate::domain::color::Rgba;
use crate::domain::fill::{Fill, FillItem};
use crate::domain::geometry::{Point, Px};
use crate::domain::item::DisplayItem;
use crate::domain::path::{PathCommand, PathItem, PathPaint};

const RESET: &str = "html,body{margin:0}";

/// The accent colour the guide's controls use.
const ACCENT: &str = "accent-color:#415f91";

fn page(body: &str, css: &str) -> DisplayListBuild {
    build(&format!("<body>{body}</body>"), &format!("{RESET}{css}"))
}

/// The fills of a page, in order.
fn fills(b: &DisplayListBuild) -> Vec<FillItem> {
    items(b)
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Fill(fill) => Some(fill.clone()),
            _ => None,
        })
        .collect()
}

/// The paths of a page, in order.
fn paths(b: &DisplayListBuild) -> Vec<PathItem> {
    items(b)
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Path(path) => Some(path.clone()),
            _ => None,
        })
        .collect()
}

/// The points of a path, in order.
fn points(path: &PathItem) -> Vec<Point> {
    path.path
        .commands
        .iter()
        .filter_map(|command| match command {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) | PathCommand::CubicTo(_, _, p) => {
                Some(*p)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_check_box_is_a_rounded_square_in_the_accent_colour() {
    let b = page(
        "<input id=box type=checkbox checked>",
        &format!("input[type=checkbox]{{width:13px;height:13px;{ACCENT}}}"),
    );
    let f = fills(&b);
    assert_eq!(f.len(), 1, "the box itself");
    assert_eq!(
        f[0].fill,
        Fill::Solid(Rgba::srgb8(0x41, 0x5f, 0x91, 255)),
        "the accent colour"
    );
    assert_eq!(f[0].shape.rect.size.width.0, 13.0, "as wide as Chrome's");
    assert!(
        (f[0].shape.radii.top_left.x.0 - 2.0).abs() < 0.01,
        "with Chrome's turn of the corner: {}",
        f[0].shape.radii.top_left.x.0
    );
}

#[test]
fn a_checked_check_box_has_a_tick_in_it() {
    let b = page(
        "<input id=box type=checkbox checked>",
        &format!("input[type=checkbox]{{width:13px;height:13px;{ACCENT}}}"),
    );
    let paths = paths(&b);
    assert_eq!(paths.len(), 1, "the tick");
    let PathPaint::Stroke(stroke) = &paths[0].paint else {
        panic!("the tick is a stroke");
    };
    assert!(
        (stroke.width.0 - 2.015).abs() < 0.01,
        "the width of Chrome's tick"
    );
    let box_origin = fills(&b)[0].shape.rect.origin;
    let tick = points(&paths[0]);
    let relative: Vec<(f32, f32)> = tick
        .iter()
        .map(|p| (p.x.0 - box_origin.x.0, p.y.0 - box_origin.y.0))
        .collect();
    assert!(
        relative
            .iter()
            .zip([(3.146, 7.046), (4.953, 9.503), (9.906, 3.198)])
            .all(|(got, want)| (got.0 - want.0).abs() < 0.01 && (got.1 - want.1).abs() < 0.01),
        "through the three points Chrome's tick runs through: {relative:?}"
    );
}

#[test]
fn an_empty_check_box_is_a_grey_line_round_white() {
    let b = page(
        "<input id=box type=checkbox>",
        &format!("input[type=checkbox]{{width:13px;height:13px;{ACCENT}}}"),
    );
    let f = fills(&b);
    assert_eq!(f.len(), 2, "the box and the white inside it");
    assert_eq!(
        f[0].fill,
        Fill::Solid(Rgba::srgb8(0x76, 0x76, 0x76, 255)),
        "the line round it is the grey of the border"
    );
    assert_eq!(
        f[1].fill,
        Fill::Solid(Rgba::srgb8(255, 255, 255, 255)),
        "and the inside is white, as Chrome paints it"
    );
    assert_eq!(
        f[1].shape.rect.size.width.0, 11.0,
        "a pixel in from the edge"
    );
    assert!(
        (f[1].shape.radii.top_left.x.0 - 1.0).abs() < 0.01,
        "and the turn of the corner is a pixel smaller, so that the two share a centre: {}",
        f[1].shape.radii.top_left.x.0
    );
}

#[test]
fn a_radio_button_is_a_ring_with_a_dot_in_it() {
    let b = page(
        "<input id=radio type=radio checked>",
        &format!("input[type=radio]{{width:13px;height:13px;{ACCENT}}}"),
    );
    let paths = paths(&b);
    assert_eq!(paths.len(), 3, "the white inside, the ring and the dot");
    // The inside is white, as Chrome paints it: the page's own colour does not show through
    // the ring.
    let PathPaint::Fill { fill, rule: _ } = &paths[0].paint else {
        panic!("the inside is a fill");
    };
    assert_eq!(
        *fill,
        Fill::Solid(Rgba::srgb8(255, 255, 255, 255)),
        "the inside of the button is white"
    );
    let PathPaint::Stroke(ring) = &paths[1].paint else {
        panic!("the ring is a stroke");
    };
    assert!(
        (ring.width.0 - 0.8398).abs() < 0.01,
        "the width of Chrome's ring: {}",
        ring.width.0
    );
    assert_eq!(
        paths[1].path.commands.len(),
        6,
        "the ring is a circle: four curves round a centre"
    );
    let PathPaint::Fill { fill, rule: _ } = &paths[2].paint else {
        panic!("the dot is a fill");
    };
    assert_eq!(*fill, Fill::Solid(Rgba::srgb8(0x41, 0x5f, 0x91, 255)));
}

#[test]
fn an_empty_radio_button_is_a_grey_ring_round_white() {
    let b = page(
        "<input id=radio type=radio>",
        &format!("input[type=radio]{{width:13px;height:13px;{ACCENT}}}"),
    );
    let paths = paths(&b);
    assert_eq!(paths.len(), 2, "the white inside and the ring");
    let PathPaint::Fill { fill, rule: _ } = &paths[0].paint else {
        panic!("the inside is a fill");
    };
    assert_eq!(
        *fill,
        Fill::Solid(Rgba::srgb8(255, 255, 255, 255)),
        "the inside of the button is white"
    );
    let PathPaint::Stroke(ring) = &paths[1].paint else {
        panic!("the ring is a stroke");
    };
    assert_eq!(
        ring.fill,
        Fill::Solid(Rgba::srgb8(0x76, 0x76, 0x76, 255)),
        "an empty radio button has the grey ring of the border"
    );
}

#[test]
fn a_slider_is_a_track_with_a_thumb_on_it() {
    let b = page(
        "<input id=level type=range min=0 max=100 value=40>",
        &format!("input[type=range]{{width:129px;height:16px;{ACCENT}}}"),
    );
    let f = fills(&b);
    // The track, the line round it, the filled part of it and the line round that.
    assert_eq!(f.len(), 4, "the track and the filled part of it");
    assert_eq!(
        f[0].shape.rect.size.height.0, 8.0,
        "the track is half as tall as the control"
    );
    assert_eq!(
        f[1].fill,
        Fill::Solid(Rgba::srgb8(0xef, 0xef, 0xef, 0xff)),
        "the track is pale grey"
    );
    let paths = paths(&b);
    assert_eq!(paths.len(), 1, "the thumb");
    let PathPaint::Fill { fill, rule: _ } = &paths[0].paint else {
        panic!("the thumb is a fill");
    };
    assert_eq!(
        *fill,
        Fill::Solid(Rgba::srgb8(0x41, 0x5f, 0x91, 0xff)),
        "the thumb is in the accent colour"
    );
    // The thumb sits at the value's share of the track, a thumb's width from either end of
    // the track's travel.
    let track = f[0].shape.rect;
    // The path of a circle runs from its right round to its top, its left and its bottom, so
    // the centre of the thumb is the middle of the two points that face each other.
    let ring = points(&paths[0]);
    let thumb = Point::new(
        Px(f32::midpoint(ring[0].x.0, ring[2].x.0)),
        Px(f32::midpoint(ring[0].y.0, ring[2].y.0)),
    );
    let travel = track.size.width.0 - 14.0;
    let want = track.origin.x.0 + 7.0 + travel * 0.4;
    assert!(
        (thumb.x.0 - want).abs() < 0.01,
        "the thumb at the value's share of the track: {} against {want}",
        thumb.x.0
    );
}
