//! The fields of a form: the line height of a text control, the units that lean on it,
//! and the boxes that cannot be seen.

use super::support::{by_id, styled};
use crate::adapters::secondary::engine::EngineDocument;
use crate::domain::element_state::ElementState;
use crate::domain::geometry::{Point, Px};

const RESET: &str = "html,body{margin:0;padding:0}";

/// A page with a stylesheet, resolved.
fn page(html: &str, css: &str) -> EngineDocument {
    styled(html, &format!("{RESET}{css}"))
}

/// The line height the engine gives a text control, in CSS pixels.
fn line_height(doc: &EngineDocument, id: &str) -> f32 {
    doc.field_line_height(by_id(doc, id))
        .expect("a text control has a line height")
}

#[test]
fn a_text_controls_content_box_is_the_line_height_of_its_font() {
    let doc = page(
        "<body><input id=i></body>",
        "input{font-family:sans-serif;font-size:16px;padding:2px;border:1px solid black}",
    );
    let line = line_height(&doc, "i");
    let height = doc.rect_of(by_id(&doc, "i")).expect("a box").size.height.0;
    assert!(
        (height - (line + 6.0)).abs() < 0.01,
        "the content box is the line height, with the padding and the border around it: \
         {height} against {line}"
    );
    assert_eq!(
        doc.computed_style(by_id(&doc, "i"), "line-height")
            .expect("styled")
            .trim(),
        "normal",
        "the author still reads the line height they wrote"
    );
}

#[test]
fn the_lh_unit_resolves_against_the_line_height_the_engine_wrote() {
    let doc = page(
        "<body><textarea id=t></textarea></body>",
        "textarea{font-family:sans-serif;font-size:16px;min-height:3lh}",
    );
    let line = line_height(&doc, "t");
    let min = doc
        .computed_style(by_id(&doc, "t"), "min-height")
        .expect("styled");
    let px: f32 = min.trim().trim_end_matches("px").parse().expect("pixels");
    let three_lines = 3.0 * line;
    assert!(
        (px - three_lines).abs() < 0.5,
        "three line heights, not nothing: {min} against {line}"
    );
    let height = doc.rect_of(by_id(&doc, "t")).expect("a box").size.height.0;
    assert!(
        height >= px - 0.5,
        "the box is as tall as its minimum: {height} against {px}"
    );
}

#[test]
fn a_field_that_sizes_to_its_content_is_as_wide_as_its_text() {
    let doc = page(
        "<body><textarea id=short>hi</textarea>\
         <textarea id=long>hello there, a much longer line of text</textarea></body>",
        "textarea{field-sizing:content;font-family:sans-serif;font-size:16px}",
    );
    let width = |id: &str| doc.rect_of(by_id(&doc, id)).expect("a box").size.width.0;
    assert!(
        width("long") > width("short"),
        "the wider text gives the wider field: {} against {}",
        width("long"),
        width("short")
    );
}

#[test]
fn a_box_whose_transform_leaves_no_area_is_not_painted() {
    let doc = page(
        "<body><div id=here></div><div id=gone></div></body>",
        "div{width:20px;height:20px;background:red}#gone{transform:scale(0,1)}",
    );
    let list = doc.build_display_list().expect("builds").list;
    let painted = |id: &str| {
        let node = by_id(&doc, id);
        list.items().iter().any(|item| item.node() == node)
    };
    assert!(painted("here"), "the box that is there is painted");
    assert!(!painted("gone"), "a box with no area is not painted");
}

#[test]
fn a_box_that_cannot_be_seen_does_not_take_the_click_meant_for_what_is_under_it() {
    let doc = page(
        "<body><div class=field id=f><input id=i></div></body>",
        ".field{position:relative}\
         .field::after{content:'';position:absolute;inset:auto 0 0;height:2px;\
         background:black;scale:0 1}",
    );
    let input = by_id(&doc, "i");
    let box_of = doc.rect_of(input).expect("a box");
    let point = Point::new(Px(box_of.origin.x.0 + 2.0), Px(box_of.origin.y.0 + 2.0));
    assert_eq!(
        doc.node_at_point(point).expect("hits"),
        Some(input),
        "the click reaches the field, not the box that cannot be seen"
    );
}

#[test]
fn a_text_control_that_has_the_focus_matches_focus_visible() {
    let mut doc = page(
        "<body><input id=i></body>",
        "input{box-sizing:border-box;height:10px}input:focus-visible{height:50px}",
    );
    let height = |doc: &EngineDocument| doc.rect_of(by_id(doc, "i")).expect("a box").size.height.0;
    let i = by_id(&doc, "i");
    doc.set_state(i, ElementState::Focus, true).expect("focus");
    doc.resolve(0.1).expect("resolve");
    assert_eq!(height(&doc), 50.0, "a focused text field shows the ring");
    doc.set_state(i, ElementState::Focus, false).expect("blur");
    doc.resolve(0.2).expect("resolve");
    assert_eq!(height(&doc), 10.0, "the ring goes when the focus goes");
}

#[test]
fn the_box_around_a_text_control_is_as_tall_as_the_control() {
    let doc = page(
        "<body><div id=line>text <input id=i></div></body>",
        "div{font-family:sans-serif;font-size:16px}\
         input{font-family:sans-serif;font-size:16px;padding:0;border:0}",
    );
    let control = doc.rect_of(by_id(&doc, "i")).expect("a box").size.height.0;
    let line = doc
        .rect_of(by_id(&doc, "line"))
        .expect("a box")
        .size
        .height
        .0;
    assert!(
        (line - control).abs() < 1.0,
        "the control crosses the line's baseline, so the line is as tall as the control: \
         {line} against {control}"
    );
}
