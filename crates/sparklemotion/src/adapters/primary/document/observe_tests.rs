//! Intersection observers, scroll state, focus scrolling, capabilities and `:has()`, on GPUI's
//! test platform.

#![expect(
    clippy::literal_string_with_formatting_args,
    reason = "CSS braces in test pages look like format arguments"
)]

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render,
    ScrollDelta, ScrollEvent, Styled as _, TestAppContext, TouchPhase, VisualTestContext, Window,
    div, point, px,
};

use super::{HtmlDocument, IntersectionEntry, IntersectionOptions, Sizing};
use crate::domain::ids::NodeId;

struct Shell {
    page: Entity<HtmlDocument>,
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div().size_full().child(self.page.clone())
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    html: &str,
    css: &str,
) -> (Entity<HtmlDocument>, &'a mut VisualTestContext) {
    let (html, css) = (html.to_owned(), format!("html,body{{margin:0}}{css}"));
    let (shell, vcx) = cx.add_window_view(move |_, cx| {
        let page = HtmlDocument::new(&html, &css, cx).expect("parses");
        Shell {
            page: cx.new(|_| page.sizing(Sizing::Fill)),
        }
    });
    vcx.update(|window, _| window.activate_window());
    vcx.run_until_parked();
    let page = vcx.read(|cx| shell.read(cx).page.clone());
    (page, vcx)
}

fn node(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, selector: &str) -> NodeId {
    vcx.read(|cx| {
        page.read(cx)
            .handle()
            .query_selector(cx, selector)
            .expect("parses")
            .expect("found")
    })
}

fn wheel(vcx: &mut VisualTestContext, dy: f32) {
    vcx.simulate_event(ScrollEvent {
        position: point(px(20.0), px(20.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-dy))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        ..ScrollEvent::default()
    });
}

#[test]
fn an_observer_reports_a_target_scrolling_into_view_without_a_resolve() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<div id=spacer></div><div id=target></div><div id=tail></div>",
        "#spacer{height:2000px}#target{height:100px}#tail{height:2000px}",
    );
    let target = node(&page, vcx, "#target");
    let seen: Rc<RefCell<Vec<IntersectionEntry>>> = Rc::default();
    let sink = Rc::clone(&seen);
    vcx.update(|_, cx| {
        page.update(cx, |page, cx| {
            let options = IntersectionOptions {
                thresholds: vec![0.0, 1.0],
                ..IntersectionOptions::default()
            };
            page.observe_intersection(
                options,
                &[target],
                move |entries, _, _| sink.borrow_mut().extend_from_slice(entries),
                cx,
            )
        })
    });
    vcx.run_until_parked();
    assert_eq!(
        seen.borrow().len(),
        1,
        "the first evaluation reports the target"
    );
    assert!(!seen.borrow()[0].is_intersecting);
    let resolves = vcx.read(|cx| page.read(cx).stats(cx).present.resolves);

    // Scroll so the whole target shows: it crosses both thresholds in one step.
    wheel(vcx, 1700.0);
    vcx.run_until_parked();
    {
        let seen = seen.borrow();
        assert_eq!(seen.len(), 2, "{seen:?}");
        assert!(seen[1].is_intersecting);
        assert!((seen[1].intersection_ratio - 1.0).abs() < 1e-3);
    }
    // A small scroll that crosses nothing reports nothing.
    wheel(vcx, 10.0);
    vcx.run_until_parked();
    assert_eq!(seen.borrow().len(), 2);
    let after = vcx.read(|cx| page.read(cx).stats(cx).present.resolves);
    assert_eq!(after, resolves, "observing runs no resolve");

    let root = vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, crate::adapters::secondary::engine::EngineDocument::root)
            .expect("a root")
    });
    let state = vcx
        .read(|cx| page.read(cx).handle().scroll_state(cx, root))
        .expect("the document scrolls");
    assert_eq!(state.offset.y.0, 1710.0);
    assert!(state.max.height.0 > 3000.0);
}

#[test]
fn tabbing_to_an_element_below_the_fold_scrolls_it_below_the_scroll_padding() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<div id=spacer></div><button id=far>far</button>",
        "html{scroll-padding-top:50px}#spacer{height:3000px}#far{display:block;height:20px}",
    );
    vcx.simulate_click(point(px(5.0), px(5.0)), Modifiers::default());
    vcx.simulate_keystrokes("tab");
    let far = node(&page, vcx, "#far");
    let (focused, top) = vcx.read(|cx| {
        let page = page.read(cx);
        let top = page
            .handle()
            .read(cx, |doc| doc.rect_of(far).map(|r| r.origin.y.0));
        (page.focused(cx), top)
    });
    assert_eq!(focused, Some(far));
    let top = top.expect("a box");
    assert!(top >= 50.0 - 0.5, "kept below the scroll padding: {top}");
}

#[test]
fn the_view_answers_supports_for_sticky_and_scroll_padding() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, "<p>x</p>", "");
    let answers = vcx.read(|cx| {
        page.read(cx).handle().read(cx, |doc| {
            (
                doc.supports("(position: sticky)"),
                doc.supports("(scroll-padding-top: 10px)"),
            )
        })
    });
    assert_eq!(answers, (true, true));
    let engine = crate::adapters::secondary::engine::EngineDocument::from_html(
        "<p>x</p>",
        crate::adapters::secondary::engine::EngineOptions::default(),
    )
    .expect("parses");
    assert!(
        !engine.supports("(position: sticky)"),
        "the engine alone does not claim it"
    );
}

#[test]
fn has_matches_again_when_a_descendant_is_hovered() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<div id=card><div id=handle></div></div>",
        "#card{height:100px;color:rgb(0,0,0)}#handle{height:40px}\
         #card:has(#handle:hover){color:rgb(255,0,0)}",
    );
    let card = node(&page, vcx, "#card");
    let color = |vcx: &mut VisualTestContext| {
        vcx.read(|cx| {
            page.read(cx)
                .handle()
                .read(cx, |doc| doc.computed_style(card, "color"))
                .expect("a style")
        })
    };
    assert_eq!(color(vcx), "rgb(0, 0, 0)");
    vcx.simulate_mouse_move(point(px(10.0), px(10.0)), None, Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(color(vcx), "rgb(255, 0, 0)");
    vcx.simulate_mouse_move(point(px(10.0), px(70.0)), None, Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(color(vcx), "rgb(0, 0, 0)");
}

#[test]
fn hover_restyles_the_hovered_element() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<div id=card><div id=handle></div></div>",
        "#card{height:100px}#handle{height:40px;color:rgb(0,0,0)}#handle:hover{color:rgb(255,0,0)}",
    );
    let handle = node(&page, vcx, "#handle");
    vcx.simulate_mouse_move(point(px(10.0), px(10.0)), None, Modifiers::default());
    vcx.run_until_parked();
    let color = vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| doc.computed_style(handle, "color"))
            .expect("a style")
    });
    assert_eq!(color, "rgb(255, 0, 0)");
}
