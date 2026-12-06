//! Transitions and animations on GPUI's test clock: values read at exact times.

use std::time::Duration;

use gpui::{
    AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render,
    ScrollDelta, ScrollEvent, Styled as _, TestAppContext, TouchPhase, VisualTestContext, Window,
    div, point, px,
};

use super::{HtmlDocument, Sizing};
use crate::domain::ids::NodeId;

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
    let (html, css) = (html.to_owned(), css.to_owned());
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

fn node(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, id: &str) -> NodeId {
    vcx.read(|cx| {
        page.read(cx)
            .handle()
            .query_selector(cx, &format!("#{id}"))
            .expect("parses")
            .expect("found")
    })
}

fn set_class(page: &Entity<HtmlDocument>, vcx: &mut VisualTestContext, id: &str, class: &str) {
    let target = node(page, vcx, id);
    vcx.update(|_, cx| {
        page.read(cx)
            .handle()
            .update(cx, |doc| doc.set_attribute(target, "class", class))
            .expect("sets");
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

fn computed(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, id: &str, prop: &str) -> String {
    let target = node(page, vcx, id);
    vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| doc.computed_style(target, prop))
            .expect("an element")
    })
}

fn opacity(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, id: &str) -> f32 {
    computed(page, vcx, id, "opacity")
        .parse()
        .expect("a number")
}

#[test]
fn animation_an_opacity_transition_is_linear_in_the_injected_clock() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<div id=t></div>",
        "#t{width:10px;height:10px;opacity:0;transition:opacity 1s linear}#t.on{opacity:1}",
    );
    set_class(&page, vcx, "t", "on");
    assert_eq!(opacity(&page, vcx, "t"), 0.0);
    advance(vcx, 250);
    assert_eq!(opacity(&page, vcx, "t"), 0.25);
    advance(vcx, 500);
    assert_eq!(opacity(&page, vcx, "t"), 0.75);
    advance(vcx, 500);
    assert_eq!(opacity(&page, vcx, "t"), 1.0);
}

fn wants_frame(page: &Entity<HtmlDocument>, vcx: &VisualTestContext) -> bool {
    vcx.read(|cx| page.read(cx).model.read(cx).wants_frame())
}

fn near(actual: f32, expected: f64) -> bool {
    (f64::from(actual) - expected).abs() < 1e-4
}

#[test]
fn animation_frames_are_asked_for_only_while_a_transition_runs() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<div id=t></div>",
        "#t{width:10px;height:10px;opacity:0;transition:opacity 100ms}#t.on{opacity:1}",
    );
    assert!(
        !wants_frame(&page, vcx),
        "an idle document asks for no frames"
    );
    set_class(&page, vcx, "t", "on");
    assert!(wants_frame(&page, vcx));
    advance(vcx, 50);
    assert!(wants_frame(&page, vcx));
    advance(vcx, 60);
    assert!(!wants_frame(&page, vcx), "settled after 100ms");
    let resolves = vcx.read(|cx| page.read(cx).stats(cx).present.resolves);
    advance(vcx, 1000);
    assert_eq!(
        vcx.read(|cx| page.read(cx).stats(cx).present.resolves),
        resolves,
        "an idle frame does no work"
    );
}

#[test]
fn animation_timing_functions_match_the_domain_easing() {
    use crate::domain::animation::{Easing, StepPosition};
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<div id=a></div><div id=b></div><div id=c></div>",
        "div{width:10px;height:10px;opacity:0}\
         #a{transition:opacity 1s ease}\
         #b{transition:opacity 1s cubic-bezier(0.1, 0.7, 0.9, 0.2)}\
         #c{transition:opacity 1s steps(4, jump-start)}\
         .on{opacity:1}",
    );
    for id in ["a", "b", "c"] {
        set_class(&page, vcx, id, "on");
    }
    let curves = [
        ("a", Easing::EASE),
        (
            "b",
            Easing::CubicBezier {
                x1: 0.1,
                y1: 0.7,
                x2: 0.9,
                y2: 0.2,
            },
        ),
        (
            "c",
            Easing::Steps {
                count: 4,
                position: StepPosition::JumpStart,
            },
        ),
    ];
    let mut elapsed = 0.0;
    for step in [100, 300, 200, 250] {
        advance(vcx, step);
        elapsed += f64::from(u32::try_from(step).expect("small")) / 1000.0;
        for (id, easing) in curves {
            let value = opacity(&page, vcx, id);
            let expected = easing.ease(elapsed, false);
            // Stylo solves a bezier for x only to within 1 / (200 * duration), 0.005 here, and
            // these curves are no steeper than 2; steps are exact.
            let tolerance = if matches!(easing, Easing::CubicBezier { .. }) {
                0.01
            } else {
                1e-4
            };
            assert!(
                (f64::from(value) - expected).abs() < tolerance,
                "{id} at {elapsed}s: {value} != {expected}"
            );
        }
    }
}

#[test]
fn animation_keyframes_follow_iterations_direction_delay_and_fill() {
    use crate::domain::animation::{Direction, Fill, Timing};
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<div id=t></div>",
        "@keyframes fade{from{opacity:0}to{opacity:1}}\
         #t{width:10px;height:10px;opacity:0.5}\
         #t.on{animation:fade 400ms linear 200ms 3 alternate backwards}",
    );
    set_class(&page, vcx, "t", "on");
    let timing = Timing {
        duration: 0.4,
        delay: 0.2,
        iterations: 3.0,
        direction: Direction::Alternate,
        fill: Fill::Backwards,
        ..Timing::default()
    };
    let mut elapsed = 0.0;
    for step in [100, 200, 300, 200, 300, 500] {
        advance(vcx, step);
        elapsed += f64::from(u32::try_from(step).expect("small")) / 1000.0;
        let expected = timing.progress(elapsed).map_or(0.5, |p| p.value);
        let value = opacity(&page, vcx, "t");
        assert!(
            near(value, expected),
            "at {elapsed}s: {value} != {expected}"
        );
    }
    assert!(!wants_frame(&page, vcx), "done after 1.4s");
}

#[test]
fn animation_individual_transforms_transition_independently() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<div id=t></div>",
        "#t{width:10px;height:10px;translate:0px;rotate:0deg;scale:1;\
         transition:translate 1s linear,rotate 2s linear,scale 1s linear 1s}\
         #t.on{translate:100px 20px;rotate:90deg;scale:3}",
    );
    set_class(&page, vcx, "t", "on");
    advance(vcx, 500);
    assert_eq!(computed(&page, vcx, "t", "translate"), "50px 10px");
    assert_eq!(computed(&page, vcx, "t", "rotate"), "22.5deg");
    assert_eq!(computed(&page, vcx, "t", "scale"), "1");
    advance(vcx, 1000);
    assert_eq!(computed(&page, vcx, "t", "translate"), "100px 20px");
    assert_eq!(computed(&page, vcx, "t", "rotate"), "67.5deg");
    assert_eq!(computed(&page, vcx, "t", "scale"), "2");
}

#[test]
fn animation_wheel_scrolling_drives_a_scroll_timeline_with_no_time_passing() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<div class=scroller id=s><header class=appbar id=bar>Messages</header>\
         <main style='height:1000px'>content</main></div>",
        "html,body { margin: 0 }\
         .scroller { height: 300px; overflow-y: auto; scroll-timeline-name: --page }\
         .appbar { position:sticky;top:0;box-sizing:border-box;height:152px;\
           animation:collapse linear both;animation-timeline:--page;animation-range:0 100px }\
         @keyframes collapse { to { height: 64px } }",
    );
    let height = |vcx: &VisualTestContext| {
        let bar = node(&page, vcx, "bar");
        vcx.read(|cx| {
            page.read(cx)
                .handle()
                .read(cx, |doc| doc.rect_of(bar).map(|r| r.size.height.0))
                .expect("laid out")
        })
    };
    assert_eq!(height(vcx), 152.0);
    for (dy, expected) in [(50.0, 108.0), (50.0, 64.0), (100.0, 64.0), (-150.0, 108.0)] {
        vcx.simulate_event(ScrollEvent {
            position: point(px(10.0), px(200.0)),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-dy))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            ..ScrollEvent::default()
        });
        vcx.run_until_parked();
        assert_eq!(height(vcx), expected, "after scrolling {dy}px");
    }
    assert!(!wants_frame(&page, vcx), "no clock-driven frames");
}
