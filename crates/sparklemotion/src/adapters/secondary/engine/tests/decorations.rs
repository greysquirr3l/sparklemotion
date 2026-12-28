//! Text decorations: a decoration on an ancestor box covers the text of its descendants.
//!
//! The rules are the ones Chrome follows, measured against it: a decoration reaches every
//! in-flow descendant, a box with `display: contents` has no box to decorate, and the text in
//! an out-of-flow box does not take the decorations of the ancestors above it.

use super::support::styled;
use crate::adapters::secondary::engine::EngineDocument;
use crate::domain::color::Rgba;
use crate::domain::item::DisplayItem;
use crate::domain::text::{DecorationLine, TextDecoration};

/// A page with a stylesheet, resolved.
fn page(html: &str, css: &str) -> EngineDocument {
    styled(html, css)
}

/// The decorations of the first run of text on the page.
fn decorations(doc: &EngineDocument) -> Option<Vec<TextDecoration>> {
    doc.build_display_list()
        .expect("builds")
        .list
        .items()
        .iter()
        .find_map(|item| match item {
            DisplayItem::GlyphRun(run) => Some(run.decorations.clone()),
            _ => None,
        })
}

/// The lines the first run of text is decorated with.
fn lines(doc: &EngineDocument) -> Vec<DecorationLine> {
    decorations(doc)
        .expect("a run of text")
        .iter()
        .map(|decoration| decoration.line)
        .collect()
}

#[test]
fn a_decoration_on_the_element_itself_covers_its_text() {
    let doc = page("<body><p>Text</p></body>", "p{text-decoration:underline}");
    assert_eq!(lines(&doc), [DecorationLine::Underline]);
}

#[test]
fn a_decoration_on_the_body_covers_the_text_of_a_paragraph() {
    let doc = page("<body><p>Text</p></body>", "body{text-decoration:underline}");
    assert_eq!(
        lines(&doc),
        [DecorationLine::Underline],
        "the decoration of the body covers the text below it"
    );
}

#[test]
fn a_decoration_on_an_ancestor_block_covers_the_text() {
    let doc = page(
        "<body><div><p>Text</p></div></body>",
        "div{text-decoration:underline}",
    );
    assert_eq!(
        lines(&doc),
        [DecorationLine::Underline],
        "the decoration of the div covers the text below it"
    );
}

#[test]
fn a_decoration_reaches_the_text_of_a_table_cell() {
    let doc = page(
        "<!doctype html><body><table><tr><td>Text</td></tr></table></body>",
        "body{text-decoration:underline}",
    );
    assert_eq!(
        lines(&doc),
        [DecorationLine::Underline],
        "the decoration of the body covers the text in the cell"
    );
}

#[test]
fn in_quirks_mode_a_decoration_does_not_reach_the_text_of_a_table_cell() {
    // In quirks mode a decoration does not propagate into a table (the quirks standard, §3.11),
    // so the text in the cell takes no decoration from the boxes above the table.
    let doc = page(
        "<body><table><tr><td>Text</td></tr></table></body>",
        "body{text-decoration:underline}",
    );
    let decorations = decorations(&doc).expect("a run of text");
    assert!(
        decorations.is_empty(),
        "the text in the cell takes no decoration: {decorations:?}"
    );
}

#[test]
fn a_decoration_does_not_reach_the_text_of_an_out_of_flow_box() {
    let doc = page(
        "<body><div><p style='position:absolute'>Text</p></div></body>",
        "div{text-decoration:underline}",
    );
    let decorations = decorations(&doc).expect("a run of text");
    assert!(
        decorations.is_empty(),
        "the text in the out-of-flow box takes no decoration: {decorations:?}"
    );
}

#[test]
fn a_decoration_on_a_box_with_display_contents_covers_nothing() {
    let doc = page(
        "<body><div style='display:contents'><p>Text</p></div></body>",
        "div{text-decoration:underline}",
    );
    let decorations = decorations(&doc).expect("a run of text");
    assert!(
        decorations.is_empty(),
        "a box with no box to decorate covers no text: {decorations:?}"
    );
}

#[test]
fn the_own_decoration_is_painted_over_the_one_of_the_ancestors() {
    let doc = page(
        "<body><p>Text</p></body>",
        "body{text-decoration:underline;color:red}p{text-decoration:underline;color:blue}",
    );
    let decorations = decorations(&doc).expect("a run of text");
    assert_eq!(
        decorations.len(),
        2,
        "the text is covered by both decorations: {decorations:?}"
    );
    assert_eq!(
        decorations[0].color,
        Rgba::srgb8(255, 0, 0, 255),
        "the decoration of the ancestor is painted first"
    );
    assert_eq!(
        decorations[1].color,
        Rgba::srgb8(0, 0, 255, 255),
        "the decoration of the element is painted over it"
    );
}
