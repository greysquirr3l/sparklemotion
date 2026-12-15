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

fn has(
    page: &Entity<HtmlDocument>,
    vcx: &mut VisualTestContext,
    id: &str,
    state: crate::domain::element_state::ElementState,
) -> bool {
    vcx.update(|_, cx| {
        let handle = page.read(cx).handle();
        let node = handle
            .query_selector(cx, &format!("#{id}"))
            .expect("parses")
            .expect("found");
        handle
            .read(cx, |doc| doc.has_state(node, state))
            .expect("an element")
    })
}

const BOXES: &str = "<div id=outer><div id=a></div><div id=b></div></div><div id=other></div>";
const BOX_CSS: &str = "#outer{height:100px}#a,#b{height:50px}#a{cursor:pointer}#other{height:50px}";

#[test]
fn input_hover_reaches_the_ancestors_and_sets_the_cursor() {
    use crate::domain::element_state::ElementState::Hover;
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, BOXES, BOX_CSS);
    vcx.simulate_mouse_move(point(px(10.0), px(10.0)), None, Modifiers::default());
    assert!(has(&page, vcx, "a", Hover));
    assert!(
        has(&page, vcx, "outer", Hover),
        ":hover matches the ancestors"
    );
    assert!(!has(&page, vcx, "b", Hover));
    let cursor = vcx.read(|cx| page.read(cx).model.read(cx).cursor());
    assert_eq!(cursor, gpui::CursorStyle::PointingHand);
    vcx.simulate_mouse_move(point(px(10.0), px(120.0)), None, Modifiers::default());
    assert!(!has(&page, vcx, "a", Hover));
    assert!(!has(&page, vcx, "outer", Hover));
    assert!(has(&page, vcx, "other", Hover));
    let cursor = vcx.read(|cx| page.read(cx).model.read(cx).cursor());
    assert_eq!(cursor, gpui::CursorStyle::Arrow);
}

#[test]
fn input_clicks_bubble_to_handlers_and_go_to_the_common_ancestor() {
    use std::cell::RefCell;
    use std::rc::Rc;

    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, BOXES, BOX_CSS);
    let seen: Rc<RefCell<Vec<(String, String)>>> = Rc::default();
    let names = vcx.update(|_, cx| {
        let handle = page.read(cx).handle();
        ["outer", "a", "b"].map(|id| {
            handle
                .query_selector(cx, &format!("#{id}"))
                .expect("parses")
                .expect("found")
        })
    });
    let name = move |node| {
        ["outer", "a", "b"]
            .into_iter()
            .zip(names)
            .find(|(_, n)| *n == node)
            .map_or_else(|| "?".to_owned(), |(s, _)| s.to_owned())
    };
    for selector in ["#a", "#outer"] {
        let seen = Rc::clone(&seen);
        vcx.update(|_, cx| {
            page.update(cx, |page, cx| {
                page.on_click(
                    selector,
                    move |event, _, _| {
                        seen.borrow_mut()
                            .push((name(event.target), name(event.current_target)));
                    },
                    cx,
                )
            })
        })
        .expect("a valid selector");
    }
    assert!(
        vcx.update(|_, cx| page.update(cx, |page, cx| page.on_click("#[", |_, _, _| {}, cx)))
            .is_err()
    );

    vcx.simulate_click(point(px(10.0), px(10.0)), Modifiers::default());
    assert_eq!(
        *seen.borrow(),
        [
            ("a".to_owned(), "a".to_owned()),
            ("a".to_owned(), "outer".to_owned())
        ]
    );
    seen.borrow_mut().clear();
    // Pressed on #a, released on #b: the click goes to #outer, which holds both.
    vcx.simulate_mouse_down(
        point(px(10.0), px(10.0)),
        gpui::MouseButton::Left,
        Modifiers::default(),
    );
    assert!(has(
        &page,
        vcx,
        "a",
        crate::domain::element_state::ElementState::Active
    ));
    vcx.simulate_mouse_up(
        point(px(10.0), px(60.0)),
        gpui::MouseButton::Left,
        Modifiers::default(),
    );
    assert!(!has(
        &page,
        vcx,
        "a",
        crate::domain::element_state::ElementState::Active
    ));
    assert_eq!(*seen.borrow(), [("outer".to_owned(), "outer".to_owned())]);
}

#[test]
fn input_a_submit_button_submits_its_form() {
    use std::cell::Cell;
    use std::rc::Rc;

    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<form id=f><button id=go>Go</button></form><button id=loose>No form</button>",
        "button{display:block;height:30px;width:100px}",
    );
    let submits = Rc::new(Cell::new(0));
    let count = Rc::clone(&submits);
    vcx.update(|_, cx| {
        page.update(cx, |page, cx| {
            page.on_submit("form", move |_, _, _| count.set(count.get() + 1), cx)
        })
    })
    .expect("a valid selector");
    vcx.simulate_click(point(px(10.0), px(10.0)), Modifiers::default());
    assert_eq!(submits.get(), 1);
    vcx.simulate_click(point(px(10.0), px(40.0)), Modifiers::default());
    assert_eq!(submits.get(), 1, "a button outside a form submits nothing");
}
