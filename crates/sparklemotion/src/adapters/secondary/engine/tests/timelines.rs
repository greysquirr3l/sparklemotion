//! Scroll-driven animations: values that follow a scroll offset, with no time passing.

use super::support::{by_id, rect, styled};
use crate::adapters::secondary::engine::EngineDocument;
use crate::domain::geometry::{Point, Px};

/// The collapsing app bar from the CSS guides: a named scroll timeline on the scroller, an
/// animation over its first 100px with only a `to` keyframe.
const HEADER_CSS: &str = "html,body{margin:0}\
    .scroller{height:300px;overflow-y:auto;scroll-timeline-name:--page}\
    .appbar{position:sticky;top:0;box-sizing:border-box;height:152px;font-size:32px;\
      background:#ffffff;animation:collapse linear both;animation-timeline:--page;\
      animation-range:0 100px}\
    @keyframes collapse{to{height:64px;font-size:22px;background:#e9eef6}}";

const HEADER_HTML: &str = "<div class=scroller id=s><header class=appbar id=bar>Messages</header>\
    <main style='height:1000px'>content</main></div>";

fn scroll(doc: &mut EngineDocument, y: f32) {
    let s = by_id(doc, "s");
    doc.scroll_to(s, Point::new(Px(0.0), Px(y)))
        .expect("scrolls");
    // No time passes: only the offset moved.
    doc.resolve(0.0).expect("resolve");
}

#[test]
fn animation_a_named_scroll_timeline_collapses_the_header_with_the_offset() {
    let mut doc = styled(HEADER_HTML, HEADER_CSS);
    let bar = by_id(&doc, "bar");
    let mut seen = Vec::new();
    for y in [0.0, 50.0, 100.0, 200.0, 50.0, 0.0] {
        scroll(&mut doc, y);
        seen.push(rect(&doc, "bar").size.height.0);
    }
    assert_eq!(seen, [152.0, 108.0, 64.0, 64.0, 108.0, 152.0]);
    scroll(&mut doc, 50.0);
    assert_eq!(
        doc.computed_style(bar, "font-size").expect("styled"),
        "27px"
    );
    let half = doc.computed_style(bar, "background-color").expect("styled");
    assert!(
        half != "rgb(255, 255, 255)" && half != "rgb(233, 238, 246)",
        "half way between white and the end colour: {half}"
    );
    scroll(&mut doc, 100.0);
    assert_eq!(
        doc.computed_style(bar, "background-color").expect("styled"),
        "rgb(233, 238, 246)"
    );
}

#[test]
fn animation_scroll_root_runs_over_the_whole_document() {
    let mut doc = styled(
        "<div id=t></div><div style='height:1600px'></div>",
        "html,body{margin:0}#t{width:10px;height:10px;opacity:1;\
         animation:fade linear both;animation-timeline:scroll(root)}\
         @keyframes fade{from{opacity:0}to{opacity:1}}",
    );
    let t = by_id(&doc, "t");
    let opacity = |doc: &EngineDocument| -> f32 {
        doc.computed_style(t, "opacity")
            .expect("styled")
            .parse()
            .expect("a number")
    };
    assert_eq!(opacity(&doc), 0.0);
    // 1610px of content in a 600px viewport scrolls 1010px.
    doc.scroll_viewport_to(Point::new(Px(0.0), Px(505.0)))
        .expect("scrolls");
    doc.resolve(0.0).expect("resolve");
    assert!((opacity(&doc) - 0.5).abs() < 1e-6, "{}", opacity(&doc));
}

#[test]
fn animation_outside_its_range_without_fill_the_element_is_unanimated() {
    let mut doc = styled(
        HEADER_HTML,
        &HEADER_CSS
            .replace("collapse linear both", "collapse linear")
            .replace("0 100px", "50px 150px"),
    );
    scroll(&mut doc, 0.0);
    assert_eq!(rect(&doc, "bar").size.height.0, 152.0, "before the range");
    scroll(&mut doc, 100.0);
    assert_eq!(rect(&doc, "bar").size.height.0, 108.0);
    scroll(&mut doc, 400.0);
    assert_eq!(rect(&doc, "bar").size.height.0, 152.0, "after it, no fill");
}

/// A 100px subject 1000px down a 400px scroller: its cover range is 600..1100px of scroll.
const VIEW_HTML: &str = "<div id=s><div style='height:1000px'></div><div id=t></div>\
    <div style='height:1000px'></div></div><div id=o></div>";

fn opacity_of(doc: &EngineDocument, id: &str) -> f32 {
    doc.computed_style(by_id(doc, id), "opacity")
        .expect("styled")
        .parse()
        .expect("a number")
}

#[test]
fn animation_a_view_timeline_follows_the_subject_through_the_scrollport() {
    let mut doc = styled(
        VIEW_HTML,
        "html,body{margin:0}#s{height:400px;overflow-y:auto}#t{height:100px}\
         #t{animation:fade linear both;animation-timeline:view()}\
         @keyframes fade{from{opacity:0}to{opacity:1}}",
    );
    for (y, expected) in [
        (0.0, 0.0),
        (600.0, 0.0),
        (850.0, 0.5),
        (975.0, 0.75),
        (1100.0, 1.0),
    ] {
        scroll(&mut doc, y);
        let value = opacity_of(&doc, "t");
        assert!((value - expected).abs() < 1e-6, "at {y}px: {value}");
    }
}

#[test]
fn animation_named_ranges_and_a_hoisted_view_timeline() {
    // `o` sits outside the scroller and reads `t`'s timeline through `timeline-scope` on body.
    let mut doc = styled(
        VIEW_HTML,
        "html,body{margin:0}body{timeline-scope:--card}#s{height:400px;overflow-y:auto}\
         #t{height:100px;view-timeline-name:--card}\
         #o{height:10px;animation:fade linear both;animation-timeline:--card;\
           animation-range:entry 0% cover 40%}\
         @keyframes fade{from{opacity:0}to{opacity:1}}",
    );
    // entry 0% is 600px; cover 40% is 800px.
    for (y, expected) in [(600.0, 0.0), (700.0, 0.5), (800.0, 1.0), (900.0, 1.0)] {
        scroll(&mut doc, y);
        let value = opacity_of(&doc, "o");
        assert!((value - expected).abs() < 1e-6, "at {y}px: {value}");
    }
}

#[test]
fn animation_under_reduced_motion_the_fallback_applies_and_nothing_is_scroll_linked() {
    use crate::domain::viewport::{MediaFeatures, MotionPreference};
    // The guide's progressive enhancement: the scroll-linked collapse only for people who have
    // not asked for less motion and engines that have scroll timelines; a plain bar otherwise.
    let css = "html,body{margin:0}\
        .scroller{height:300px;overflow-y:auto;scroll-timeline-name:--page}\
        .appbar{box-sizing:border-box;height:80px}\
        @media (prefers-reduced-motion: no-preference){\
          @supports (animation-timeline: scroll()){\
            .appbar{height:152px;animation:collapse linear both;animation-timeline:--page;\
              animation-range:0 100px}}}\
        @keyframes collapse{to{height:64px}}";
    let mut doc = styled(HEADER_HTML, css);
    scroll(&mut doc, 50.0);
    assert_eq!(
        rect(&doc, "bar").size.height.0,
        108.0,
        "scroll-linked by default"
    );
    doc.set_media(MediaFeatures {
        motion: MotionPreference::Reduce,
        ..MediaFeatures::default()
    })
    .expect("media");
    for y in [0.0, 50.0, 200.0] {
        scroll(&mut doc, y);
        assert_eq!(
            rect(&doc, "bar").size.height.0,
            80.0,
            "the fallback at {y}px"
        );
    }
}

#[test]
fn animation_a_scroll_timeline_animates_a_registered_custom_property() {
    let mut doc = styled(
        HEADER_HTML,
        &format!(
            "{HEADER_CSS}@property --hue{{syntax:'<number>';inherits:false;initial-value:0}}\
             @keyframes tint{{to{{--hue:200}}}}\
             .appbar{{animation:tint linear both;animation-timeline:--page;\
               animation-range:0 100px;width:calc(var(--hue) * 1px)}}"
        ),
    );
    scroll(&mut doc, 25.0);
    assert_eq!(rect(&doc, "bar").size.width.0, 50.0);
    scroll(&mut doc, 100.0);
    assert_eq!(rect(&doc, "bar").size.width.0, 200.0);
}
