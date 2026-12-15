//! Scroll snapping: the areas a scroll container snaps to.
//!
//! The shim moves the three scroll-snap properties to custom properties, and the builder
//! reads them back: a container that sets `scroll-snap-type` collects the areas under it,
//! and a box that sets the type captures the areas below it.

use super::support::styled;
use crate::application::present_frame::{FrameInput, Presenter};
use crate::domain::geometry::{Point, Px};
use crate::domain::ids::NodeId;
use crate::domain::snap::{Axis, SnapAlign, SnapType};
use crate::domain::spatial::SpatialKind;
use crate::domain::viewport::MediaFeatures;

/// A box that scrolls sideways with two items in it.
const STRIP_HTML: &str =
    "<div id=strip><div id=one class=item></div><div id=two class=item></div></div>";

const STRIP_CSS: &str = "html,body{margin:0}#strip{display:flex;width:200px;height:200px;\
    overflow:auto;scroll-snap-type:x mandatory}.item{flex:none;width:200px;height:100px;\
    background:#c0d8f0;scroll-snap-align:start}";

#[test]
fn a_container_that_snaps_collects_its_areas() {
    let doc = styled(STRIP_HTML, STRIP_CSS);
    let build = doc.build_display_list().expect("builds");
    let container = build.snap.first().expect("a snapping container");
    assert_eq!(
        container.x,
        SnapType::Mandatory,
        "the horizontal axis is mandatory"
    );
    assert_eq!(
        container.y,
        SnapType::None,
        "the vertical axis does not snap"
    );
    assert_eq!(container.targets.len(), 2, "both items are areas");
    let positions = container.positions(Axis::X);
    assert_eq!(positions.len(), 2);
    assert_eq!(
        positions[0].0,
        Px(0.0),
        "the first item is at the scrollport's start"
    );
    assert_eq!(positions[1].0, Px(200.0), "and the second 200px along");
}

#[test]
fn a_container_with_scroll_padding_has_a_smaller_snapport() {
    let doc = styled(
        STRIP_HTML,
        "html,body{margin:0}#strip{display:flex;width:200px;height:200px;\
         overflow:auto;scroll-snap-type:x mandatory;scroll-padding-left:30px}\
         .item{flex:none;width:200px;height:100px;background:#c0d8f0;scroll-snap-align:start}",
    );
    let build = doc.build_display_list().expect("builds");
    let container = build.snap.first().expect("a snapping container");
    assert_eq!(
        container.snapport.origin.x,
        Px(30.0),
        "the snapport starts after the padding"
    );
    assert_eq!(
        container.snapport.size.width,
        Px(170.0),
        "and is that much narrower"
    );
    let positions = container.positions(Axis::X);
    assert_eq!(
        positions.len(),
        1,
        "the first item cannot reach the start of the snapport"
    );
    assert_eq!(
        positions[0].0,
        Px(170.0),
        "and the second sits at the start of the snapport"
    );
}

#[test]
fn a_container_reads_the_scroll_padding_shorthand() {
    let doc = styled(
        STRIP_HTML,
        "html,body{margin:0}#strip{display:flex;width:200px;height:200px;\
         overflow:auto;scroll-snap-type:x mandatory;scroll-padding:10px 20px}\
         .item{flex:none;width:200px;height:100px;background:#c0d8f0;scroll-snap-align:start}",
    );
    let build = doc.build_display_list().expect("builds");
    let container = build.snap.first().expect("a snapping container");
    assert_eq!(container.snapport.origin.x, Px(20.0), "left and right");
    assert_eq!(container.snapport.origin.y, Px(10.0), "top and bottom");
    assert_eq!(container.snapport.size.width, Px(160.0));
    assert_eq!(container.snapport.size.height, Px(180.0));
}

#[test]
fn a_longhand_overrides_the_scroll_padding_shorthand() {
    let doc = styled(
        STRIP_HTML,
        "html,body{margin:0}#strip{display:flex;width:200px;height:200px;\
         overflow:auto;scroll-snap-type:x mandatory;scroll-padding:10px;\
         scroll-padding-left:40px}\
         .item{flex:none;width:200px;height:100px;background:#c0d8f0;scroll-snap-align:start}",
    );
    let build = doc.build_display_list().expect("builds");
    let container = build.snap.first().expect("a snapping container");
    assert_eq!(container.snapport.origin.x, Px(40.0), "the longhand wins");
    assert_eq!(
        container.snapport.origin.y,
        Px(10.0),
        "the shorthand still gives the top"
    );
}

#[test]
fn a_container_reads_the_logical_scroll_padding_names() {
    let doc = styled(
        STRIP_HTML,
        "html,body{margin:0}#strip{display:flex;width:200px;height:200px;\
         overflow:auto;scroll-snap-type:x mandatory;scroll-padding-inline-start:30px;\
         scroll-padding-block:7px 9px}\
         .item{flex:none;width:200px;height:100px;background:#c0d8f0;scroll-snap-align:start}",
    );
    let build = doc.build_display_list().expect("builds");
    let container = build.snap.first().expect("a snapping container");
    assert_eq!(
        container.snapport.origin.x,
        Px(30.0),
        "the inline start is the left in a horizontal writing mode"
    );
    assert_eq!(
        container.snapport.origin.y,
        Px(7.0),
        "the block start is the top"
    );
    assert_eq!(
        container.snapport.size.height,
        Px(184.0),
        "and the block end takes 9 more off the bottom"
    );
}

#[test]
fn a_physical_longhand_wins_over_a_logical_one() {
    let doc = styled(
        STRIP_HTML,
        "html,body{margin:0}#strip{display:flex;width:200px;height:200px;\
         overflow:auto;scroll-snap-type:x mandatory;scroll-padding-top:5px;\
         scroll-padding-block-start:9px}\
         .item{flex:none;width:200px;height:100px;background:#c0d8f0;scroll-snap-align:start}",
    );
    let build = doc.build_display_list().expect("builds");
    let container = build.snap.first().expect("a snapping container");
    assert_eq!(
        container.snapport.origin.y,
        Px(5.0),
        "the physical longhand wins, because which was written last is lost"
    );
}

#[test]
fn a_container_reads_a_percentage_padding() {
    let doc = styled(
        STRIP_HTML,
        "html,body{margin:0}#strip{display:flex;width:200px;height:200px;\
         overflow:auto;scroll-snap-type:x mandatory;scroll-padding-left:10%}\
         .item{flex:none;width:200px;height:100px;background:#c0d8f0;scroll-snap-align:start}",
    );
    let build = doc.build_display_list().expect("builds");
    let container = build.snap.first().expect("a snapping container");
    assert_eq!(
        container.snapport.origin.x,
        Px(20.0),
        "a tenth of the scrollport's width"
    );
}

#[test]
fn a_container_reads_a_font_relative_padding() {
    let doc = styled(
        STRIP_HTML,
        "html,body{margin:0}html{font-size:20px}#strip{display:flex;width:200px;height:200px;\
         overflow:auto;scroll-snap-type:x mandatory;scroll-padding-left:2rem;\
         scroll-padding-top:1em;font-size:30px}\
         .item{flex:none;width:200px;height:100px;background:#c0d8f0;scroll-snap-align:start}",
    );
    let build = doc.build_display_list().expect("builds");
    let container = build.snap.first().expect("a snapping container");
    assert_eq!(
        container.snapport.origin.x,
        Px(40.0),
        "twice the root element's font size"
    );
    assert_eq!(
        container.snapport.origin.y,
        Px(30.0),
        "and the element's own font size"
    );
}

#[test]
fn a_container_reads_a_calculated_padding() {
    let doc = styled(
        STRIP_HTML,
        "html,body{margin:0}#strip{display:flex;width:200px;height:200px;\
         overflow:auto;scroll-snap-type:x mandatory;scroll-padding-left:calc(10% + 5px)}\
         .item{flex:none;width:200px;height:100px;background:#c0d8f0;scroll-snap-align:start}",
    );
    let build = doc.build_display_list().expect("builds");
    let container = build.snap.first().expect("a snapping container");
    assert_eq!(
        container.snapport.origin.x,
        Px(25.0),
        "a tenth of the scrollport's width and five pixels"
    );
}

#[test]
fn a_container_reads_a_compared_padding() {
    let doc = styled(
        STRIP_HTML,
        "html,body{margin:0}#strip{display:flex;width:200px;height:200px;\
         overflow:auto;scroll-snap-type:x mandatory;scroll-padding-left:min(10%, 5px);\
         scroll-padding-top:max(10%, 30px)}\
         .item{flex:none;width:200px;height:100px;background:#c0d8f0;scroll-snap-align:start}",
    );
    let build = doc.build_display_list().expect("builds");
    let container = build.snap.first().expect("a snapping container");
    assert_eq!(
        container.snapport.origin.x,
        Px(5.0),
        "the smaller of the two, a fifth of the width and five pixels"
    );
    assert_eq!(
        container.snapport.origin.y,
        Px(30.0),
        "and the larger, a fifth of the height and thirty pixels"
    );
}

#[test]
fn a_container_reads_a_clamped_padding() {
    let doc = styled(
        STRIP_HTML,
        "html,body{margin:0}#strip{display:flex;width:200px;height:200px;\
         overflow:auto;scroll-snap-type:x mandatory;scroll-padding-left:clamp(10px, 50%, 40px)}\
         .item{flex:none;width:200px;height:100px;background:#c0d8f0;scroll-snap-align:start}",
    );
    let build = doc.build_display_list().expect("builds");
    let container = build.snap.first().expect("a snapping container");
    assert_eq!(
        container.snapport.origin.x,
        Px(40.0),
        "half the width is above the bound, so the bound is used"
    );
}

#[test]
fn a_padding_in_a_unit_the_engine_cannot_read_is_no_padding() {
    let doc = styled(
        STRIP_HTML,
        "html,body{margin:0}#strip{display:flex;width:200px;height:200px;\
         overflow:auto;scroll-snap-type:x mandatory;scroll-padding-left:2ex}\
         .item{flex:none;width:200px;height:100px;background:#c0d8f0;scroll-snap-align:start}",
    );
    let build = doc.build_display_list().expect("builds");
    let container = build.snap.first().expect("a snapping container");
    assert_eq!(
        container.snapport.origin.x,
        Px(0.0),
        "a font metric needs the font's own measures"
    );
}

#[test]
fn a_document_that_does_not_snap_collects_nothing() {
    let doc = styled(
        STRIP_HTML,
        "html,body{margin:0}#strip{width:200px;height:200px;overflow:auto}",
    );
    let build = doc.build_display_list().expect("builds");
    assert!(build.snap.is_empty(), "no container asks to snap");
}

#[test]
fn a_box_that_sets_the_type_captures_the_areas_below_it() {
    let doc = styled(
        "<div id=scroller><div id=item><div id=sub></div></div><div id=snapped></div></div>",
        "html,body{margin:0}#scroller{width:100px;height:100px;overflow:auto;\
         scroll-snap-type:y mandatory}#item{height:100px;scroll-snap-type:y mandatory}\
         #sub{height:100px;scroll-snap-align:center}#snapped{height:100px;\
         scroll-snap-align:center}",
    );
    let build = doc.build_display_list().expect("builds");
    let container = build.snap.first().expect("a snapping container");
    assert_eq!(
        container.targets.len(),
        1,
        "only the area outside the capturing box"
    );
    assert_eq!(
        container.targets[0].node,
        doc.element_by_id("snapped").expect("exists")
    );
    assert_eq!(container.targets[0].y, SnapAlign::Center);
    let positions = container.positions(Axis::Y);
    assert_eq!(positions.len(), 1);
    assert_eq!(
        positions[0].0,
        Px(100.0),
        "the area is 100 to 200, so its centre is 150, and the snapport centre is 50"
    );
}
/// The frame input the presenter takes.
fn input() -> FrameInput {
    FrameInput {
        media: MediaFeatures::default(),
        now_seconds: 0.0,
        revision: 0,
    }
}

/// The offset the scroll frame of `node` is at.
fn offset_of(presenter: &Presenter, node: NodeId) -> Point {
    let frame = presenter.current().expect("a frame");
    frame
        .placed
        .spatial()
        .iter()
        .find_map(|entry| {
            if entry.node != node {
                return None;
            }
            match entry.kind {
                SpatialKind::Scroll {
                    offset,
                    scrollport: _,
                    content_size: _,
                } => Some(offset),
                _ => None,
            }
        })
        .expect("a scroll frame")
}

#[test]
fn a_mandatory_container_advances_one_position_per_scroll() {
    let mut doc = styled(STRIP_HTML, STRIP_CSS);
    let mut presenter = Presenter::default();
    presenter.present(&mut doc, input()).expect("presents");
    let strip = doc.element_by_id("strip").expect("exists");
    assert_eq!(
        offset_of(&presenter, strip),
        Point::default(),
        "it starts at the top"
    );
    // A small scroll still advances one position, because a mandatory container never rests
    // between two.
    presenter
        .scroll(
            Point::new(Px(10.0), Px(10.0)),
            Point::new(Px(10.0), Px(0.0)),
        )
        .expect("scrolls");
    assert_eq!(
        offset_of(&presenter, strip).x,
        Px(200.0),
        "the second item is where it comes to rest"
    );
}

/// Three items in a strip, the middle one marked scroll-snap-stop: always.
const BARRIER_HTML: &str = "<div id=strip><div id=one class=item></div><div id=two class=item></div>\
     <div id=three class=item></div></div>";

const BARRIER_CSS: &str = "html,body{margin:0}#strip{display:flex;width:200px;height:200px;\
    overflow:auto;scroll-snap-type:x mandatory}.item{flex:none;width:200px;height:100px;\
    background:#c0d8f0;scroll-snap-align:start}#two{scroll-snap-stop:always}";

#[test]
fn an_absolute_scroll_takes_the_nearest_position_and_passes_over_the_barrier() {
    let mut doc = styled(BARRIER_HTML, BARRIER_CSS);
    let mut presenter = Presenter::default();
    presenter.present(&mut doc, input()).expect("presents");
    let strip = doc.element_by_id("strip").expect("exists");
    // The items are at 0, 200 and 400, and the middle one is a barrier.
    presenter
        .scroll_to(strip, Point::new(Px(500.0), Px(0.0)))
        .expect("scrolls");
    assert_eq!(
        offset_of(&presenter, strip).x,
        Px(400.0),
        "a scroll to a place takes the position nearest to it"
    );
}

#[test]
fn a_relative_scroll_stops_at_the_barrier() {
    let mut doc = styled(BARRIER_HTML, BARRIER_CSS);
    let mut presenter = Presenter::default();
    presenter.present(&mut doc, input()).expect("presents");
    let strip = doc.element_by_id("strip").expect("exists");
    presenter
        .scroll(
            Point::new(Px(10.0), Px(10.0)),
            Point::new(Px(500.0), Px(0.0)),
        )
        .expect("scrolls");
    assert_eq!(
        offset_of(&presenter, strip).x,
        Px(200.0),
        "a scroll that moves stops at the area it may not pass over"
    );
}

#[test]
fn a_proximity_container_comes_to_rest_on_the_nearest_position() {
    // The same strip, but the container snaps only when it is near a position.
    let css = STRIP_CSS.replace(
        "scroll-snap-type:x mandatory",
        "scroll-snap-type:x proximity",
    );
    let mut doc = styled(STRIP_HTML, &css);
    let mut presenter = Presenter::default();
    presenter.present(&mut doc, input()).expect("presents");
    let strip = doc.element_by_id("strip").expect("exists");
    presenter
        .scroll(
            Point::new(Px(10.0), Px(10.0)),
            Point::new(Px(10.0), Px(0.0)),
        )
        .expect("scrolls");
    assert_eq!(
        offset_of(&presenter, strip).x,
        Px(10.0),
        "a proximity container moves freely while the scroll runs"
    );
    let (node, to) = presenter.settle(0.0).expect("comes to rest");
    assert_eq!(node, strip);
    assert_eq!(to.x, Px(0.0), "it comes back to where it came from");
}
