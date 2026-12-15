//! Scroll snapping in a window: the container comes to rest on its position, and the engine's
//! offset follows the scroll that takes it there.

use std::time::Duration;

use gpui::{
    AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render,
    ScrollDelta, ScrollEvent, Styled as _, TestAppContext, TouchPhase, VisualTestContext, Window,
    div, point, px,
};

use super::{HtmlDocument, Sizing};
use crate::domain::geometry::{Point, Px};
use crate::domain::ids::NodeId;
use crate::domain::item::DisplayItem;

struct Shell {
    page: Entity<HtmlDocument>,
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div().size_full().child(self.page.clone())
    }
}

/// A window showing `html` styled by `css`, its first frame painted at time 0.
fn open<'a>(
    cx: &'a mut TestAppContext,
    html: &str,
    css: &str,
) -> (Entity<HtmlDocument>, &'a mut VisualTestContext) {
    let css = format!("html,body{{margin:0}}{css}");
    let html = html.to_owned();
    let (shell, vcx) = cx.add_window_view(move |_, cx| {
        let page = HtmlDocument::new(&html, &css, cx).expect("parses");
        Shell {
            page: cx.new(|_| page.sizing(Sizing::Fill)),
        }
    });
    vcx.run_until_parked();
    let page = vcx.read(|cx| shell.read(cx).page.clone());
    (page, vcx)
}

fn wheel(vcx: &mut VisualTestContext, x: f32, y: f32, dy: f32) {
    vcx.simulate_event(ScrollEvent {
        position: point(px(x), px(y)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-dy))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        ..ScrollEvent::default()
    });
    vcx.run_until_parked();
}

/// Moves the clock on by `ms` and draws the frame the display link would. The test platform has
/// no display link, so `request_animation_frame` alone draws nothing.
fn advance(vcx: &mut VisualTestContext, ms: u64) {
    vcx.executor().advance_clock(Duration::from_millis(ms));
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
}

/// Where the fill of the element with `id` is in the last painted flat list.
fn top_of(page: &Entity<HtmlDocument>, vcx: &mut VisualTestContext, id: &str) -> f32 {
    vcx.update(|_, cx| {
        let handle = page.read(cx).handle();
        let node = handle
            .query_selector(cx, &format!("#{id}"))
            .expect("parses")
            .expect("found");
        let frame = handle.frame(cx).expect("painted");
        frame
            .flat
            .items()
            .iter()
            .find_map(|i| match i {
                DisplayItem::Fill(f) if f.node == node => Some(f.shape.rect.origin.y.0),
                _ => None,
            })
            .expect("the element paints")
    })
}

/// A scroller with two items in it, one screen tall.
const STRIP: &str = "<div id=strip><div id=one></div><div id=two></div></div>";

/// A scroller with three items in it, one screen tall.
const LONG_STRIP: &str =
    "<div id=strip><div id=one></div><div id=two></div><div id=three></div></div>";

/// The items of the strip, as a scroller that snaps on the vertical axis.
fn strip_css(strictness: &str) -> String {
    format!(
        "#strip{{height:100px;overflow-y:auto;scroll-snap-type:y {strictness}}}\
         #one,#two{{height:100px;background:#c0d8f0;scroll-snap-align:start}}"
    )
}

/// The three items of the longer strip, as a scroller that snaps on the vertical axis.
fn long_strip_css(strictness: &str) -> String {
    format!(
        "#strip{{height:100px;overflow-y:auto;scroll-snap-type:y {strictness}}}\
         #one,#two,#three{{height:100px;background:#c0d8f0;scroll-snap-align:start}}"
    )
}

/// The node with `id` in the document.
fn node(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, id: &str) -> NodeId {
    vcx.read(|cx| {
        page.read(cx)
            .handle()
            .query_selector(cx, &format!("#{id}"))
            .expect("parses")
            .expect("found")
    })
}

#[test]
fn a_mandatory_container_advances_one_position_per_scroll() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, STRIP, &strip_css("mandatory"));
    assert_eq!(
        top_of(&page, vcx, "two"),
        100.0,
        "the second item is below the first"
    );
    wheel(vcx, 50.0, 50.0, 10.0);
    assert_eq!(
        top_of(&page, vcx, "two"),
        0.0,
        "a mandatory container never rests between two positions"
    );
}

#[test]
fn a_proximity_container_comes_to_rest_where_it_came_from() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, STRIP, &strip_css("proximity"));
    wheel(vcx, 50.0, 50.0, 10.0);
    assert_eq!(
        top_of(&page, vcx, "two"),
        90.0,
        "a proximity container moves freely while the scroll runs"
    );
    // The scroll has to be still before the container comes to rest, and the scroll that takes
    // it there takes a quarter of a second.
    advance(vcx, 200);
    advance(vcx, 300);
    assert_eq!(
        top_of(&page, vcx, "two"),
        100.0,
        "and it comes back where it came from"
    );
}

#[test]
fn the_end_key_takes_the_container_to_its_last_position() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, LONG_STRIP, &long_strip_css("mandatory"));
    // The pointer is over the strip, and the click gives the document the focus its keys
    // need.
    vcx.simulate_mouse_move(point(px(10.0), px(50.0)), None, Modifiers::default());
    vcx.simulate_click(point(px(10.0), px(50.0)), Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(
        top_of(&page, vcx, "two"),
        100.0,
        "the second item is below the first"
    );
    vcx.simulate_keystrokes("end");
    vcx.run_until_parked();
    assert_eq!(
        top_of(&page, vcx, "three"),
        0.0,
        "the end key takes the container to the position nearest its end"
    );
}

#[test]
fn a_programmatic_scroll_takes_the_position_nearest_to_it() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, LONG_STRIP, &long_strip_css("mandatory"));
    let strip = node(&page, vcx, "strip");
    vcx.update(|_, cx| {
        page.update(cx, |doc, cx| {
            doc.scroll_to(strip, Point::new(Px(0.0), Px(120.0)), cx)
        })
    });
    vcx.run_until_parked();
    assert_eq!(
        top_of(&page, vcx, "two"),
        0.0,
        "a scroll to a place takes the position nearest to it"
    );
}

#[test]
fn a_container_with_scroll_padding_rests_with_the_padding_clear() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        LONG_STRIP,
        "#strip{height:100px;overflow-y:auto;scroll-snap-type:y mandatory;\
         scroll-padding-top:20px}\
         #one,#two,#three{height:100px;background:#c0d8f0;scroll-snap-align:start}",
    );
    wheel(vcx, 50.0, 50.0, 10.0);
    assert_eq!(
        top_of(&page, vcx, "two"),
        20.0,
        "the item comes to rest below the scroll padding"
    );
}

#[test]
fn a_container_with_a_percentage_padding_rests_with_the_padding_clear() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        LONG_STRIP,
        "#strip{height:100px;overflow-y:auto;scroll-snap-type:y mandatory;\
         scroll-padding-top:10%}\
         #one,#two,#three{height:100px;background:#c0d8f0;scroll-snap-align:start}",
    );
    wheel(vcx, 50.0, 50.0, 10.0);
    assert_eq!(
        top_of(&page, vcx, "two"),
        10.0,
        "the item comes to rest a tenth of the scrollport below its top"
    );
}

#[test]
fn a_container_with_a_compared_padding_rests_with_the_padding_clear() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        LONG_STRIP,
        "#strip{height:100px;overflow-y:auto;scroll-snap-type:y mandatory;\
         scroll-padding-top:min(10%, 5px)}\
         #one,#two,#three{height:100px;background:#c0d8f0;scroll-snap-align:start}",
    );
    wheel(vcx, 50.0, 50.0, 10.0);
    assert_eq!(
        top_of(&page, vcx, "two"),
        5.0,
        "the item comes to rest below the smaller of the two lengths"
    );
}

#[test]
fn a_container_that_does_not_snap_asks_for_no_frames_after_a_scroll() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        STRIP,
        "#strip{height:100px;overflow-y:auto}#one,#two{height:100px;background:#c0d8f0}",
    );
    wheel(vcx, 50.0, 50.0, 10.0);
    assert_eq!(top_of(&page, vcx, "two"), 90.0, "it scrolled");
    let wants = vcx.read(|cx| page.read(cx).model.read(cx).wants_frame());
    assert!(
        !wants,
        "a document that does not snap asks for no extra frames"
    );
}
