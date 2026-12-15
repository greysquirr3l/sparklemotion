//! Horizontal scrolling: a scroller that scrolls sideways, and the view timeline that follows it.
//!
//! A horizontal scroller is the shape a carousel has: a strip of items in a box that scrolls
//! sideways, each item animating as it crosses the scrollport. These tests pin the two
//! properties that shape needs: the strip scrolls sideways, and `view(inline)` follows an item
//! along the horizontal axis.

use super::support::{by_id, styled};
use crate::adapters::secondary::engine::EngineDocument;
use crate::domain::geometry::{Point, Px};

/// A strip of three 200px items in a 300px box that scrolls sideways.
const STRIP_HTML: &str = "<div id=strip><div id=one class=item></div>\
    <div id=two class=item></div><div id=three class=item></div></div>";

const STRIP_CSS: &str = "html,body{margin:0}#strip{display:flex;width:300px;height:200px;overflow-x:auto}\
    .item{flex:none;width:200px;height:100px;background:#c0d8f0}";

/// Scrolls the strip sideways to `x` and resolves, so the timelines see the new offset.
fn scroll(doc: &mut EngineDocument, x: f32) {
    let strip = by_id(doc, "strip");
    doc.scroll_to(strip, Point::new(Px(x), Px(0.0)))
        .expect("scrolls");
    doc.resolve(0.0).expect("resolve");
}

/// The opacity `id` shows.
fn opacity_of(doc: &EngineDocument, id: &str) -> f32 {
    let node = by_id(doc, id);
    doc.computed_style(node, "opacity")
        .expect("styled")
        .parse()
        .expect("a number")
}

#[test]
fn a_scroller_with_horizontal_overflow_scrolls_sideways() {
    let mut doc = styled(STRIP_HTML, STRIP_CSS);
    let strip = by_id(&doc, "strip");
    let three = by_id(&doc, "three");

    // The strip is 600px of content in a 300px box, so it can move 300px sideways.
    let at = doc
        .scroll_to(strip, Point::new(Px(500.0), Px(0.0)))
        .expect("scrolls");
    assert_eq!(at.x, Px(300.0), "clamped to the scroll range");
    assert_eq!(at.y, Px(0.0), "the vertical offset does not move");

    // The third item started at x=400 and ends 300px to the left of where it was.
    let moved = doc.rect_of(three).expect("has a box");
    assert!(
        moved.origin.x.0 < 400.0,
        "the third item moved left: {}",
        moved.origin.x.0
    );
}

#[test]
fn a_view_timeline_follows_its_subject_along_the_horizontal_axis() {
    let mut doc = styled(
        STRIP_HTML,
        &format!(
            "{STRIP_CSS}#one{{animation:fade linear both;animation-timeline:view(inline)}}\
             @keyframes fade{{from{{opacity:0}}to{{opacity:1}}}}"
        ),
    );
    // A view timeline runs over the `cover` range by default: from the scroll offset where the
    // subject's start edge reaches the scrollport's end edge, to the offset where its end
    // edge leaves the scrollport's start edge. The item is 200px wide in a 300px scrollport
    // and starts at the scrollport's start edge, so the range runs from -300px to 200px, and
    // the offsets below sit 300px, 400px and 500px along a 500px range.
    for (x, expected) in [(0.0, 0.6), (100.0, 0.8), (200.0, 1.0)] {
        scroll(&mut doc, x);
        let value = opacity_of(&doc, "one");
        assert!(
            (value - expected).abs() < 1e-6,
            "at {x}px sideways: {value}, expected {expected}"
        );
    }
}
