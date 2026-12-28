//! The fields of a form: the line height of a text control, the units that lean on it,
//! and the boxes that cannot be seen.

use super::support::{by_id, rect, styled};
use crate::adapters::secondary::engine::EngineDocument;
use crate::domain::border::{BorderItem, BorderStyle as DomainStyle};
use crate::domain::element_state::ElementState;
use crate::domain::geometry::{Point, Px};
use crate::domain::item::DisplayItem;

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

/// The computed value of a property, trimmed.
fn style(doc: &EngineDocument, id: &str, property: &str) -> String {
    doc.computed_style(by_id(doc, id), property)
        .expect("styled")
        .trim()
        .to_owned()
}

/// The border the display list draws around a node.
fn border_of(doc: &EngineDocument, id: &str) -> BorderItem {
    let node = by_id(doc, id);
    doc.build_display_list()
        .expect("builds")
        .list
        .items()
        .iter()
        .find_map(|item| match item {
            DisplayItem::Border(border) if border.node == node => Some(border.clone()),
            _ => None,
        })
        .expect("a border")
}

/// The baseline of the first run of text on the page.
fn first_baseline(doc: &EngineDocument) -> f32 {
    doc.build_display_list()
        .expect("builds")
        .list
        .items()
        .iter()
        .find_map(|item| match item {
            DisplayItem::GlyphRun(run) => Some(run.origin.y.0),
            _ => None,
        })
        .expect("a run of text")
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
/// Chrome's own sheet gives a text control a two-pixel inset frame in the colour of
/// Chrome's frame, with a padding of one pixel over two; a textarea gets a one-pixel solid
/// frame and a padding of two all round.
#[test]
fn the_user_agent_sheet_gives_a_text_control_chromes_frame() {
    let doc = page("<body><input id=i><textarea id=t></textarea></body>", "");
    assert_eq!(style(&doc, "i", "border-top-width"), "2px");
    assert_eq!(style(&doc, "i", "border-top-style"), "inset");
    assert_eq!(style(&doc, "i", "border-top-color"), "rgb(118, 118, 118)");
    assert_eq!(style(&doc, "i", "padding-top"), "1px");
    assert_eq!(style(&doc, "i", "padding-left"), "2px");
    assert_eq!(style(&doc, "t", "border-top-width"), "1px");
    assert_eq!(style(&doc, "t", "border-top-style"), "solid");
    assert_eq!(style(&doc, "t", "border-top-color"), "rgb(118, 118, 118)");
    assert_eq!(style(&doc, "t", "padding-top"), "2px");
}

/// The margins Chrome gives the controls that are not text fields: a check box and a radio
/// button stand a little in from the text beside them, a slider a little further.
#[test]
fn the_user_agent_sheet_gives_the_other_controls_chromes_margins() {
    let doc = page(
        "<body><input id=box type=checkbox><input id=radio type=radio><input id=level type=range></body>",
        "",
    );
    assert_eq!(style(&doc, "box", "margin-left"), "4px");
    assert_eq!(style(&doc, "box", "margin-right"), "3px");
    assert_eq!(style(&doc, "box", "margin-top"), "3px");
    assert_eq!(style(&doc, "box", "width"), "13px");
    assert_eq!(style(&doc, "radio", "margin-left"), "5px");
    assert_eq!(style(&doc, "radio", "margin-right"), "3px");
    assert_eq!(style(&doc, "level", "margin-left"), "2px");
    assert_eq!(style(&doc, "level", "width"), "129px");
}

/// Chrome draws the frame of a text control itself: one pixel of the border's colour, at the
/// edge of the border box, whatever the border's own style says.
#[test]
fn the_frame_of_a_text_control_is_the_line_chrome_draws() {
    let doc = page("<body><input id=i></body>", "");
    let border = border_of(&doc, "i");
    for side in border.sides() {
        assert_eq!(side.width.0, 1.0, "one pixel of frame");
        assert_eq!(side.style, DomainStyle::Solid, "a solid line");
        assert_eq!(
            side.color.to_srgb8(),
            [118, 118, 118, 255],
            "Chrome's colour"
        );
    }
}

/// A border the author wrote is the author's own, and is painted as CSS says: not as
/// Chrome's frame.
#[test]
fn a_border_of_the_authors_own_is_painted_as_the_author_wrote_it() {
    let doc = page(
        "<body><input id=i></body>",
        "input{border:4px solid rgb(255, 0, 0)}",
    );
    let border = border_of(&doc, "i");
    for side in border.sides() {
        assert_eq!(side.width.0, 4.0, "the author's own width");
        assert_eq!(side.style, DomainStyle::Solid, "the author's own style");
        assert_eq!(
            side.color.to_srgb8(),
            [255, 0, 0, 255],
            "the author's own colour"
        );
    }
}

/// Chrome puts the text of a text control on the baseline of the line it stands in, so the
/// control's box crosses that baseline: it reaches above it and below it, and the line's
/// descent reaches as far down as the box does.
#[test]
fn a_text_control_crosses_the_line_it_stands_in() {
    let doc = page(
        "<body><div id=line>text <input id=i></div></body>",
        "div{font-family:sans-serif;font-size:16px} input{font-family:sans-serif;font-size:16px}",
    );
    let baseline = first_baseline(&doc);
    let control = rect(&doc, "i");
    assert!(
        control.origin.y.0 < baseline && control.bottom().0 > baseline,
        "the box crosses the baseline: {:?} against {baseline}",
        (control.origin.y.0, control.bottom().0),
    );
    let line = rect(&doc, "line");
    assert!(
        (line.bottom().0 - control.bottom().0).abs() < 0.01,
        "the line's descent reaches the bottom of the box: {} against {}",
        line.bottom().0,
        control.bottom().0,
    );
}

/// The alignment the engine writes to put a text control's box across the baseline is the
/// engine's own business: the author reads the alignment they wrote, the computed style says
/// so, and an alignment of their own is left alone.
#[test]
fn the_engines_own_alignment_is_not_the_authors_own() {
    let doc = page(
        "<body><div id=line>text <input id=i></div></body>",
        "div{font-family:sans-serif;font-size:16px} input{font-family:sans-serif;font-size:16px}",
    );
    assert_eq!(
        style(&doc, "i", "vertical-align"),
        "baseline",
        "the author reads the alignment they wrote",
    );
    let own = page(
        "<body><div id=line>text <input id=i></div></body>",
        "div{font-family:sans-serif;font-size:16px}          input{font-family:sans-serif;font-size:16px;vertical-align:middle}",
    );
    assert_eq!(
        style(&own, "i", "vertical-align"),
        "middle",
        "an alignment of the author's own is left alone",
    );
}

/// Chrome's own sheet gives a button, and the button flavours of an input, a border box: a
/// height or width the author sets is the border box, so the padding and the border fit
/// inside it. Blitz's sheet gives them a border and a padding but no border box, so a
/// button came out four pixels taller and wider than Chrome's.
#[test]
fn the_user_agent_sheet_gives_a_button_its_border_box() {
    let doc = page(
        "<body><button id=b>first</button>\
         <input id=i type=button value=second>\
         <input id=s type=submit value=third>\
         <input id=r type=reset value=fourth></body>",
        "button,input{display:block;height:20px;width:60px}",
    );
    for id in ["b", "i", "s", "r"] {
        assert_eq!(
            style(&doc, id, "box-sizing"),
            "border-box",
            "{id} is a border box, as Chrome's sheet has it",
        );
        assert_eq!(rect(&doc, id).size.height.0, 20.0, "{id} is 20 pixels tall");
        assert_eq!(rect(&doc, id).size.width.0, 60.0, "{id} is 60 pixels wide");
    }
}

/// A button whose width is the whole line still fits inside it: the padding and the border
/// are inside the border box, so the button does not overflow the page it sits in.
#[test]
fn a_button_whose_width_is_the_line_fits_inside_it() {
    let doc = page(
        "<body><div id=line><button id=b>first</button></div></body>",
        "button{width:100%;padding:4px;border:2px solid black}",
    );
    let line = rect(&doc, "line");
    let button = rect(&doc, "b");
    assert_eq!(
        button.size.width.0, line.size.width.0,
        "the button is the line wide"
    );
    assert!(
        button.origin.x.0 + button.size.width.0 <= line.origin.x.0 + line.size.width.0 + 0.01,
        "the button stays inside the line",
    );
}

/// Chrome's sheet gives a button the small form font, not the page's. The engine's font
/// size lands on the 1/64 pixel grid the cascade works in, so it reads a hair under the
/// 13.3333 pixels Chrome writes, which is too little to see.
#[test]
fn the_user_agent_sheet_gives_a_button_the_form_font() {
    let doc = page(
        "<body><button id=b>first</button><input id=i type=button value=second></body>",
        "",
    );
    for id in ["b", "i"] {
        let size = style(&doc, id, "font-size");
        let size = size
            .strip_suffix("px")
            .and_then(|n| n.parse::<f32>().ok())
            .unwrap_or_else(|| panic!("{id} has a font size in pixels, not {size}"));
        assert!(
            (size - 13.3333).abs() < 0.01,
            "{id} has the form font, not {size}",
        );
    }
}
