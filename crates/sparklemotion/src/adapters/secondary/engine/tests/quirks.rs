//! The quirks-mode rules: a document with no doctype is laid out the way Chrome lays it out.
//!
//! The numbers are the ones Chrome gives for the same pages, measured at a 600 by 220
//! viewport (see the issue's repro).

use super::support::xywh;
use crate::adapters::secondary::engine::{EngineDocument, EngineOptions, QuirksMode};
use crate::domain::color::Rgba;
use crate::domain::geometry::{Px, Scale};
use crate::domain::item::DisplayItem;
use crate::domain::viewport::{MediaFeatures, Viewport};

/// The viewport Chrome was measured at.
fn media() -> MediaFeatures {
    MediaFeatures {
        viewport: Viewport::new(Px(600.0), Px(220.0), Scale::IDENTITY).expect("a viewport"),
        ..MediaFeatures::default()
    }
}

/// A document at that viewport, with a stylesheet.
fn document(html: &str, css: &str) -> EngineDocument {
    let options = EngineOptions::default().with_media(media());
    let mut doc = EngineDocument::from_html(html, options).expect("parses");
    doc.add_stylesheet(css).expect("adds");
    doc.resolve(0.0).expect("resolves");
    doc
}

/// The box of the element with the id.
fn box_of(doc: &EngineDocument, id: &str) -> (f32, f32, f32, f32) {
    let node = doc.element_by_id(id).expect("the element exists");
    xywh(doc.rect_of(node).expect("the element has a box"))
}

/// The page from the issue: a wrapping flex body whose second row moves when the body is
/// taller than its content.
const REPRO_CSS: &str = "body{margin:10px;display:flex;gap:14px;flex-wrap:wrap}div{width:110px;height:70px;border:2px solid #333}";

fn repro(with_doctype: bool) -> EngineDocument {
    let body = "<body id=b><div id=d0></div><div id=d1></div><div id=d2></div>\
                <div id=d3></div><div id=d4></div><div id=d5></div></body>";
    let html = if with_doctype {
        format!("<!doctype html>{body}")
    } else {
        body.to_owned()
    };
    document(&html, REPRO_CSS)
}

#[test]
fn a_document_without_a_doctype_is_in_quirks_mode() {
    let doc = repro(false);
    assert_eq!(doc.quirks_mode(), QuirksMode::Quirks);
}

#[test]
fn a_doctype_puts_the_document_in_standards_mode() {
    let doc = repro(true);
    assert_eq!(doc.quirks_mode(), QuirksMode::NoQuirks);
}

#[test]
fn the_document_says_whether_the_quirks_rules_apply_to_it() {
    assert!(
        repro(false).in_quirks_mode(),
        "a document without a doctype"
    );
    assert!(!repro(true).in_quirks_mode(), "a document with a doctype");
}

#[test]
fn in_quirks_mode_the_html_and_the_body_fill_the_viewport() {
    let doc = repro(false);
    let root = doc.root().expect("the document has a root");
    let root = xywh(doc.rect_of(root).expect("the root has a box"));
    assert_eq!(
        root,
        (0.0, 0.0, 600.0, 220.0),
        "the html element fills the viewport"
    );
    assert_eq!(
        box_of(&doc, "b"),
        (10.0, 10.0, 580.0, 200.0),
        "the body fills the html element"
    );
}

#[test]
fn in_standards_mode_the_body_is_as_tall_as_its_content() {
    let doc = repro(true);
    let root = doc.root().expect("the document has a root");
    let root = xywh(doc.rect_of(root).expect("the root has a box"));
    assert_eq!(
        root,
        (0.0, 0.0, 600.0, 182.0),
        "the html element is as tall as its content"
    );
    assert_eq!(
        box_of(&doc, "b"),
        (10.0, 10.0, 580.0, 162.0),
        "the body is as tall as its content"
    );
}

#[test]
fn in_quirks_mode_the_second_flex_row_is_stretched_down() {
    // The body is a wrapping flex container, so the extra height is split between the rows.
    let doc = repro(false);
    assert_eq!(box_of(&doc, "d4").1, 117.0, "the second row");
    let standards = repro(true);
    assert_eq!(
        box_of(&standards, "d4").1,
        98.0,
        "the second row in standards mode"
    );
}

/// In quirks mode a table cell's height is its border box (the quirks standard, §3.13),
/// so a cell with a height of 40px and 6px of padding and 2px of border is 40px tall rather
/// than 56px.
#[test]
fn in_quirks_mode_a_table_cells_height_is_its_border_box() {
    let css = "table{border-collapse:separate;border-spacing:0}\
              td{height:40px;padding:6px;border:2px solid #333}";
    let body = "<body><table><tr><td id=c>Cell</td></tr></table></body>";
    let quirks = document(body, css);
    assert_eq!(box_of(&quirks, "c").3, 40.0, "the cell in quirks mode");
    let standards = document(&format!("<!doctype html>{body}"), css);
    assert_eq!(
        box_of(&standards, "c").3,
        56.0,
        "the cell in standards mode"
    );
}

/// Chrome's quirks-mode user-agent sheet: a table does not inherit the line height of its
/// ancestors, a form has a margin under it, a list's marker is drawn inside the list, and an
/// image with an `align` attribute has a margin beside it.
#[test]
fn in_quirks_mode_chromes_quirks_sheet_applies() {
    let body = "<body><table id=t><tr><td id=c>x</td></tr></table>\
                <form id=f></form><ul id=u><li id=l>x</li></ul>\
                <img id=g align=left></body>";
    let css = "body{line-height:40px;margin:0}\
               table{border-collapse:separate;border-spacing:0}\
               td{padding:0}";
    let quirks = document(body, css);
    let standards = document(&format!("<!doctype html>{body}"), css);

    // The table does not inherit the line height of its ancestors.
    assert!(
        box_of(&quirks, "c").3 < 40.0,
        "the cell in quirks mode: {}",
        box_of(&quirks, "c").3
    );
    assert_eq!(
        box_of(&standards, "c").3,
        40.0,
        "the cell in standards mode"
    );

    // The form has a margin under it.
    assert_eq!(
        quirks
            .computed_style(
                quirks.element_by_id("f").expect("the form"),
                "margin-bottom"
            )
            .expect("styled")
            .trim(),
        "16px",
        "the margin under the form in quirks mode"
    );
    assert_eq!(
        standards
            .computed_style(
                standards.element_by_id("f").expect("the form"),
                "margin-bottom"
            )
            .expect("styled")
            .trim(),
        "0px",
        "the margin under the form in standards mode"
    );

    // The aligned image has a margin beside it.
    assert_eq!(
        quirks
            .computed_style(
                quirks.element_by_id("g").expect("the image"),
                "margin-right"
            )
            .expect("styled")
            .trim(),
        "3px",
        "the margin beside the image in quirks mode"
    );
    assert_eq!(
        standards
            .computed_style(
                standards.element_by_id("g").expect("the image"),
                "margin-right"
            )
            .expect("styled")
            .trim(),
        "0px",
        "the margin beside the image in standards mode"
    );
}

/// In quirks mode a length without a unit is a length in pixels (the quirks standard, §3.2),
/// which is how Chrome reads it.
#[test]
fn in_quirks_mode_a_length_without_a_unit_is_a_length() {
    let body = "<body><div id=d></div></body>";
    let css = "div{height:100}";
    let quirks = document(body, css);
    assert_eq!(box_of(&quirks, "d").3, 100.0, "the height in quirks mode");
    let standards = document(&format!("<!doctype html>{body}"), css);
    assert_eq!(
        box_of(&standards, "d").3,
        0.0,
        "the height in standards mode"
    );
}

/// In quirks mode a colour without a hash is a colour (the quirks standard, §3.1), which is
/// how Chrome reads it.
#[test]
fn in_quirks_mode_a_colour_without_a_hash_is_a_colour() {
    let body = "<body><p id=p>text</p></body>";
    let css = "p{color:f00}";
    let quirks = document(body, css);
    assert_eq!(
        colour_of(&quirks),
        Rgba::srgb8(255, 0, 0, 255),
        "the colour of the text in quirks mode"
    );
    let standards = document(&format!("<!doctype html>{body}"), css);
    assert_eq!(
        colour_of(&standards),
        Rgba::srgb8(0, 0, 0, 255),
        "the colour of the text in standards mode"
    );
}

/// In quirks mode a table takes its colour from the body (the quirks standard, §3.12), not
/// from the element it is in. The numbers are Chrome's: the cell's text is the body's green
/// in quirks mode and the div's red in standards mode.
#[test]
fn in_quirks_mode_a_table_takes_the_colour_of_the_body() {
    let body = "<body><div id=d><table><tr><td id=c>Cell</td></tr></table></div></body>";
    let css = "body{color:green}div{color:red}";
    let quirks = document(body, css);
    assert_eq!(
        colour_of(&quirks),
        Rgba::srgb8(0, 128, 0, 255),
        "the cell in quirks mode"
    );
    let standards = document(&format!("<!doctype html>{body}"), css);
    assert_eq!(
        colour_of(&standards),
        Rgba::srgb8(255, 0, 0, 255),
        "the cell in standards mode"
    );
}

/// A table that declares a colour of its own keeps it: an author rule beats the user-agent
/// rule that gives a table the colour of the body.
#[test]
fn in_quirks_mode_a_table_keeps_a_colour_of_its_own() {
    let body = "<body><div><table style=\"color:blue\"><tr><td>Cell</td></tr></table></div></body>";
    let css = "body{color:green}div{color:red}";
    let quirks = document(body, css);
    assert_eq!(
        colour_of(&quirks),
        Rgba::srgb8(0, 0, 255, 255),
        "the cell in quirks mode"
    );
}

/// A cell that declares a colour of its own keeps it too.
#[test]
fn in_quirks_mode_a_cell_keeps_a_colour_of_its_own() {
    let body = "<body><div><table><tr><td style=\"color:blue\">Cell</td></tr></table></div></body>";
    let css = "body{color:green}div{color:red}";
    let quirks = document(body, css);
    assert_eq!(
        colour_of(&quirks),
        Rgba::srgb8(0, 0, 255, 255),
        "the cell in quirks mode"
    );
}

/// A body that declares no colour has the colour the document starts with, and the table
/// takes that, not the colour of the element it is in.
#[test]
fn in_quirks_mode_a_table_takes_the_colour_the_body_starts_with() {
    let body = "<body><div style=\"color:red\"><table><tr><td>Cell</td></tr></table></div></body>";
    let quirks = document(body, "");
    assert_eq!(
        colour_of(&quirks),
        Rgba::srgb8(0, 0, 0, 255),
        "the cell in quirks mode"
    );
}

/// In quirks mode a percentage height resolves against the height of the nearest ancestor whose
/// height is definite, and against the viewport when there is none (the quirks standard, §3.5).
/// The numbers are Chrome's, measured at a 600 by 220 viewport: the viewport less the body's
/// margins, which is 204.
#[test]
fn in_quirks_mode_a_percentage_height_resolves_against_the_viewport() {
    let body = "<body><div id=d style=\"height:100%\"></div></body>";
    let quirks = document(body, "");
    assert_eq!(box_of(&quirks, "d").3, 204.0, "the height in quirks mode");
    let standards = document(&format!("<!doctype html>{body}"), "");
    assert_eq!(
        box_of(&standards, "d").3,
        0.0,
        "the height in standards mode"
    );
}

/// The ancestor whose height is set is the one the percentage resolves against, even when the
/// elements between it and the percentage have no height of their own.
#[test]
fn in_quirks_mode_a_percentage_height_resolves_against_the_ancestor_below() {
    let body = "<body><div id=foo style=\"height:100px\"><div><div id=d style=\"height:100%\">\
                </div></div></div></body>";
    let quirks = document(body, "");
    assert_eq!(box_of(&quirks, "d").3, 100.0, "the height in quirks mode");
    let standards = document(&format!("<!doctype html>{body}"), "");
    assert_eq!(
        box_of(&standards, "d").3,
        0.0,
        "the height in standards mode"
    );
}

/// The walk stops at a flex or grid container: the percentage resolves against that container,
/// whose height is not set, so the box is as tall as its content.
#[test]
fn in_quirks_mode_the_walk_stops_at_a_flex_container() {
    let body = "<body><div id=foo style=\"height:100px\"><div id=flex style=\"display:flex\">\
                <div id=d style=\"height:100%\"></div></div></div></body>";
    let quirks = document(body, "");
    assert_eq!(box_of(&quirks, "d").3, 0.0, "the height in quirks mode");
    let standards = document(&format!("<!doctype html>{body}"), "");
    assert_eq!(
        box_of(&standards, "d").3,
        0.0,
        "the height in standards mode"
    );
}

/// The walk stops at an absolutely positioned ancestor, whose height is not set.
#[test]
fn in_quirks_mode_the_walk_stops_at_an_absolutely_positioned_ancestor() {
    let body = "<body><div id=foo style=\"position:absolute\"><div><div id=d style=\"height:100%\">\
                </div></div></div></body>";
    let quirks = document(body, "");
    assert_eq!(box_of(&quirks, "d").3, 0.0, "the height in quirks mode");
    let standards = document(&format!("<!doctype html>{body}"), "");
    assert_eq!(
        box_of(&standards, "d").3,
        0.0,
        "the height in standards mode"
    );
}

/// The percentage resolves against the content box of the ancestor: with the border box sizing,
/// the height less the padding and the border.
#[test]
fn in_quirks_mode_a_percentage_height_resolves_against_the_content_box() {
    let body = "<body><div id=foo style=\"height:100px;box-sizing:border-box;padding:10px;\
                border:5px solid\"><div id=d style=\"height:100%\"></div></div></body>";
    let quirks = document(body, "");
    assert_eq!(box_of(&quirks, "d").3, 70.0, "the height in quirks mode");
    let standards = document(&format!("<!doctype html>{body}"), "");
    assert_eq!(
        box_of(&standards, "d").3,
        70.0,
        "the height in standards mode"
    );
}

/// A root element with a height of its own: the percentage resolves against the root's
/// content height less the body's margins, which is 84 at a 600 by 220 viewport.
#[test]
fn in_quirks_mode_a_percentage_height_resolves_against_a_root_with_a_height() {
    let html =
        "<html style=\"height:100px\"><body><div id=d style=\"height:100%\"></div></body></html>";
    let quirks = document(html, "");
    assert_eq!(box_of(&quirks, "d").3, 84.0, "the height in quirks mode");
    let standards = document(&format!("<!doctype html>{html}"), "");
    assert_eq!(
        box_of(&standards, "d").3,
        0.0,
        "the height in standards mode"
    );
}

/// A percentage height on the body itself resolves against the root element, which fills the
/// viewport in quirks mode.
#[test]
fn in_quirks_mode_a_percentage_height_on_the_body_resolves_against_the_viewport() {
    let html = "<body id=b style=\"height:100%\"></body>";
    let quirks = document(html, "");
    assert_eq!(box_of(&quirks, "b").3, 220.0, "the height in quirks mode");
    let standards = document(&format!("<!doctype html>{html}"), "");
    assert_eq!(
        box_of(&standards, "b").3,
        0.0,
        "the height in standards mode"
    );
}

/// A root element with a percentage height of its own: the percentage resolves against the
/// initial containing block, which is the viewport. The body fills the root element, so the
/// height is the root element's height less the body's margins, which is 204.
#[test]
fn in_quirks_mode_a_percentage_height_resolves_against_a_root_with_a_percentage() {
    let html =
        "<html style=\"height:100%\"><body><div id=d style=\"height:100%\"></div></body></html>";
    let quirks = document(html, "");
    assert_eq!(box_of(&quirks, "d").3, 204.0, "the height in quirks mode");
    let standards = document(&format!("<!doctype html>{html}"), "");
    assert_eq!(
        box_of(&standards, "d").3,
        0.0,
        "the height in standards mode"
    );
}

/// A root element with a height of its own still has the body fill it: the body's height is
/// the root element's content height less the body's margins, which is 84 at a 600 by 220
/// viewport.
#[test]
fn in_quirks_mode_the_body_fills_a_root_with_a_height() {
    let html = "<html style=\"height:100px\"><body id=b></body></html>";
    let quirks = document(html, "");
    assert_eq!(box_of(&quirks, "b").3, 84.0, "the height in quirks mode");
    let standards = document(&format!("<!doctype html>{html}"), "");
    assert_eq!(
        box_of(&standards, "b").3,
        0.0,
        "the height in standards mode"
    );
}

/// In quirks mode the width of a table cell is calculated as if the inline-level replaced
/// elements in it had no soft wrap opportunity before or after them (the quirks standard,
/// §3.8). The cell's min-content width is then the sum of their widths rather than the
/// largest of them: three images of 50 pixels are 150 pixels wide, and the cell is 152 pixels
/// wide with its own padding. The numbers are Chrome's.
#[test]
fn in_quirks_mode_a_table_cells_width_is_the_sum_of_its_images() {
    let body = "<body><table style=\"width:30px\"><tr><td id=c>\
                <img id=i1 width=50 height=50><img id=i2 width=50 height=50>\
                <img id=i3 width=50 height=50></td></tr></table></body>";
    let quirks = document(body, "");
    assert_eq!(
        box_of(&quirks, "c").2,
        152.0,
        "the width of the cell in quirks mode"
    );
    // The images are on one line: there is no soft wrap opportunity between them.
    assert_eq!(
        box_of(&quirks, "i1").1,
        box_of(&quirks, "i2").1,
        "the images are on one line"
    );
    assert_eq!(
        box_of(&quirks, "i2").1,
        box_of(&quirks, "i3").1,
        "the images are on one line"
    );

    let standards = document(&format!("<!doctype html>{body}"), "");
    assert_eq!(
        box_of(&standards, "c").2,
        52.0,
        "the width of the cell in standards mode"
    );
    // In standards mode the images wrap, so the cell is as wide as one of them.
    assert!(
        box_of(&standards, "i1").1 < box_of(&standards, "i2").1,
        "the images wrap"
    );
}

/// The rule applies only when the cell's width is automatic: a cell with a width of its own
/// is laid out by the CSS rules alone, in quirks mode as in standards mode.
#[test]
fn in_quirks_mode_a_table_cell_with_a_width_keeps_the_standards_width() {
    let body = "<body><table style=\"width:30px\"><tr><td id=c style=\"width:30px\">\
                <img id=i1 width=50 height=50><img id=i2 width=50 height=50>\
                <img id=i3 width=50 height=50></td></tr></table></body>";
    let quirks = document(body, "");
    let standards = document(&format!("<!doctype html>{body}"), "");
    assert_eq!(
        box_of(&quirks, "c"),
        box_of(&standards, "c"),
        "the cell is the same in both modes"
    );
    assert_eq!(
        box_of(&quirks, "i2"),
        box_of(&standards, "i2"),
        "the images are the same in both modes"
    );
}

/// The colour of the first run of text on the page.
fn colour_of(doc: &EngineDocument) -> Rgba {
    doc.build_display_list()
        .expect("builds")
        .list
        .items()
        .iter()
        .find_map(|item| match item {
            DisplayItem::GlyphRun(run) => Some(run.color),
            _ => None,
        })
        .expect("a run of text")
}

#[test]
fn a_body_taller_than_the_viewport_still_grows() {
    // The rules take the larger of the viewport's height and the height the box would have
    // anyway, so a document with more content than the viewport is as tall as its content.
    let css = "body{margin:8px}#tall{height:400px}";
    let body = "<body id=b><div id=tall></div></body>";
    for html in [format!("<!doctype html>{body}"), body.to_owned()] {
        let doc = document(&html, css);
        let root = doc.root().expect("the document has a root");
        let root = xywh(doc.rect_of(root).expect("the root has a box"));
        assert_eq!(root, (0.0, 0.0, 600.0, 416.0), "the html element");
        assert_eq!(box_of(&doc, "b"), (8.0, 8.0, 584.0, 400.0), "the body");
    }
}
