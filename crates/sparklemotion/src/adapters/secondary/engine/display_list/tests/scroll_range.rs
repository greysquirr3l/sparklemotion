//! How far the document and its scroll containers can scroll. A descendant that clips its
//! content, or scrolls it, adds its own box to the range and nothing beyond that box.

use super::support::{Built, built};
use crate::domain::scroll::scroll_state;

const RESET: &str = "html,body{margin:0}";

/// The largest scroll offset of the frame made for `node`, as `(x, y)`.
fn range_of(page: &Built, node: crate::domain::ids::NodeId) -> (f32, f32) {
    let state = scroll_state(page.placed.spatial(), node).expect("it scrolls");
    (state.max.width.0, state.max.height.0)
}

/// How far the document scrolls in the default 800 by 600 viewport.
fn document_range(html: &str) -> (f32, f32) {
    let page = built(&format!("<!doctype html>{html}"), RESET);
    let root = page.doc.root().expect("has a root");
    range_of(&page, root)
}

#[test]
fn content_that_nothing_clips_is_in_the_range() {
    let html = "<div style='height:200px'><div style='height:3000px;width:1000px'></div></div>";
    assert_eq!(document_range(html), (200.0, 2400.0));
}

#[test]
fn the_document_does_not_scroll_to_content_a_descendant_clips() {
    for clip in [
        "overflow:hidden",
        "overflow:clip",
        "overflow:auto",
        "overflow-y:auto",
        "overflow:scroll",
        "contain:paint",
    ] {
        let html = format!(
            "<div style='height:200px;{clip}'><div style='height:3000px;width:2000px'></div></div>"
        );
        assert_eq!(document_range(&html), (0.0, 0.0), "{clip}");
    }
}

#[test]
fn a_box_that_clips_still_counts_itself() {
    let html = "<div style='height:900px;overflow:hidden'><div style='height:3000px'></div></div>";
    assert_eq!(document_range(html), (0.0, 300.0));
}

#[test]
fn a_clip_deeper_in_the_page_holds_too() {
    let html = "<div style='height:100px'><div style='height:700px'>\
        <div style='height:200px;overflow:hidden'><div style='height:3000px'></div></div>\
        </div></div>";
    assert_eq!(document_range(html), (0.0, 100.0));
}

#[test]
fn a_positioned_box_escapes_a_clip_that_is_not_around_its_containing_block() {
    let child = "<div style='position:absolute;top:0;height:3000px;width:10px'></div>";
    let escapes = format!("<div style='height:200px;overflow:hidden'>{child}</div>");
    assert_eq!(document_range(&escapes), (0.0, 2400.0));
    let held = format!("<div style='height:200px;overflow:hidden;position:relative'>{child}</div>");
    assert_eq!(document_range(&held), (0.0, 0.0));
}

#[test]
fn a_transform_moves_the_box_that_clips() {
    let html = "<div style='height:200px;overflow:hidden;transform:translateY(500px)'>\
        <div style='height:3000px'></div></div>";
    assert_eq!(document_range(html), (0.0, 100.0));
}

#[test]
fn a_scroll_container_does_not_count_what_a_scroller_inside_it_holds() {
    let page = built(
        "<!doctype html><div id=outer style='height:300px;overflow:auto'>\
         <div id=inner style='height:400px;overflow:auto'><div style='height:3000px'></div></div>\
         </div>",
        RESET,
    );
    assert_eq!(range_of(&page, page.node("outer")).1, 100.0);
    assert_eq!(range_of(&page, page.node("inner")).1, 2600.0);
}
