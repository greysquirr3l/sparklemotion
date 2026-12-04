//! Input on a document in a window of GPUI's test platform: wheel scrolling.

use gpui::{
    AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render,
    ScrollDelta, ScrollEvent, Styled as _, TestAppContext, TouchPhase, VisualTestContext, Window,
    div, point, px,
};

use super::{HtmlDocument, Sizing};
use crate::domain::item::DisplayItem;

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

#[test]
fn input_wheel_scrolling_a_large_document_runs_no_resolve_and_no_build() {
    let mut cx = TestAppContext::single();
    let rows = "<p>row</p>".repeat(2000);
    let (page, vcx) = open(
        &mut cx,
        &format!("<main id=m>{rows}</main>"),
        "p{margin:0;height:10px}main{background:#eee}",
    );
    let before = vcx.read(|cx| page.read(cx).stats(cx).present);
    for _ in 0..100 {
        wheel(vcx, 50.0, 50.0, 30.0);
    }
    vcx.run_until_parked();
    let after = vcx.read(|cx| page.read(cx).stats(cx).present);
    assert_eq!(after.resolves, before.resolves, "no resolve");
    assert_eq!(after.builds, before.builds, "no display list build");
    assert_eq!(after.scrolls - before.scrolls, 100);
    assert_eq!(top_of(&page, vcx, "m"), -3000.0);
    let engine = vcx.read(|cx| {
        page.read(cx).handle().read(
            cx,
            crate::adapters::secondary::engine::EngineDocument::viewport_scroll,
        )
    });
    assert_eq!(engine.y.0, 3000.0, "the engine scrolled with it");
}

#[test]
fn input_nested_scroll_containers_scroll_independently() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<div id=outer><div id=a></div><div id=inner><div id=b></div></div><div id=c></div></div>",
        "#outer{height:300px;overflow:auto}#a,#c{height:200px;background:red}\
         #inner{height:100px;overflow:auto}#b{height:400px;background:blue}",
    );
    // The pointer is over the inner scroller (at 200..300 of the outer content).
    wheel(vcx, 20.0, 250.0, 50.0);
    assert_eq!(top_of(&page, vcx, "b"), 200.0 - 50.0, "the inner one moved");
    assert_eq!(top_of(&page, vcx, "a"), 0.0, "the outer one did not");
    // Over the outer scroller only.
    wheel(vcx, 20.0, 20.0, 40.0);
    assert_eq!(top_of(&page, vcx, "a"), -40.0);
    assert_eq!(top_of(&page, vcx, "b"), 200.0 - 50.0 - 40.0);
    // The inner one at its end hands the delta to the outer one.
    let inner_y = 200.0 - 40.0 + 50.0;
    wheel(vcx, 20.0, inner_y, 1000.0);
    let stats = vcx.read(|cx| page.read(cx).stats(cx).present);
    assert_eq!(stats.resolves, 1, "{stats:?}");
}

#[test]
fn input_a_sticky_header_stays_pinned_while_content_scrolls_under_it() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<div id=s><div id=head></div><div id=body></div></div>",
        "#s{height:100px;overflow:auto}#head{position:sticky;top:0;height:20px;background:red}\
         #body{height:500px;background:blue}",
    );
    let mut body = 20.0_f32;
    for step in 1..=5 {
        body -= 30.0;
        wheel(vcx, 20.0, 50.0, 30.0);
        assert_eq!(top_of(&page, vcx, "head"), 0.0, "pinned after {step} steps");
        assert_eq!(top_of(&page, vcx, "body"), body);
    }
}
