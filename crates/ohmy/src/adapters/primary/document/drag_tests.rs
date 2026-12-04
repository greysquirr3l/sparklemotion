//! Selection, copying and drag and drop on a document, on GPUI's test platform.

#![expect(
    clippy::literal_string_with_formatting_args,
    reason = "CSS braces in test pages look like format arguments"
)]

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AppContext as _, Context, Entity, ExternalPaths, FileDropEvent, IntoElement, Modifiers,
    MouseButton, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext,
    Window, div, point, px,
};

use super::{DomEvent, DomEventKind, HtmlDocument, Sizing};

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

fn record(
    page: &Entity<HtmlDocument>,
    vcx: &mut VisualTestContext,
    kind: &str,
    selector: &str,
) -> Rc<RefCell<Vec<DomEvent>>> {
    let seen: Rc<RefCell<Vec<DomEvent>>> = Rc::default();
    let sink = Rc::clone(&seen);
    let kind = kind.to_owned();
    let selector = selector.to_owned();
    vcx.update(|_, cx| {
        page.update(cx, |page, cx| {
            let handler = move |event: &DomEvent, _: &mut Window, _: &mut gpui::App| {
                sink.borrow_mut().push(event.clone());
            };
            match kind.as_str() {
                "drop" => page.on_drop(&selector, handler, cx),
                "dragstart" => page.on_drag_start(&selector, handler, cx),
                _ => page.on_drag_over(&selector, handler, cx),
            }
        })
    })
    .expect("a valid selector");
    seen
}

#[test]
fn dragging_across_text_selects_it_and_copy_puts_it_on_the_clipboard() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<p id=p>Hello world</p>",
        "p{margin:0;font:20px sans-serif;height:30px}",
    );
    vcx.simulate_mouse_down(
        point(px(1.0), px(10.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx.simulate_mouse_move(
        point(px(600.0), px(10.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx.simulate_mouse_up(
        point(px(600.0), px(10.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    let selected = vcx.read(|cx| page.read(cx).selected_text(cx));
    assert_eq!(selected.as_deref(), Some("Hello world"));
    let highlighted = vcx.read(|cx| {
        page.read(cx).handle().frame(cx).is_some_and(|frame| {
            frame.flat.items().iter().any(|i| {
                matches!(i, crate::domain::item::DisplayItem::Fill(f)
                    if f.fill == crate::domain::fill::Fill::Solid(
                        crate::domain::color::Rgba::srgb8(0xb4, 0xd5, 0xfe, 0xff)))
            })
        })
    });
    assert!(highlighted, "the selection is painted");
    vcx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-c"
    });
    let copied = vcx.read(|cx| cx.read_from_clipboard().and_then(|c| c.text()));
    assert_eq!(copied.as_deref(), Some("Hello world"));
}

#[test]
fn a_draggable_element_drops_on_a_target_with_dragstart_dragover_and_drop() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<div id=card draggable=true>Card</div><div id=bin></div>",
        "#card{height:40px}#bin{height:100px}",
    );
    let started = record(&page, vcx, "dragstart", "#card");
    let over = record(&page, vcx, "dragover", "#bin");
    let dropped = record(&page, vcx, "drop", "#bin");
    let ids = vcx.update(|_, cx| {
        let handle = page.read(cx).handle();
        ["card", "bin"].map(|id| {
            handle
                .query_selector(cx, &format!("#{id}"))
                .expect("parses")
                .expect("found")
        })
    });
    vcx.simulate_mouse_down(
        point(px(10.0), px(10.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx.simulate_mouse_move(
        point(px(10.0), px(30.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx.simulate_mouse_move(
        point(px(10.0), px(80.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx.simulate_mouse_move(
        point(px(12.0), px(82.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx.simulate_mouse_up(
        point(px(12.0), px(82.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert_eq!(started.borrow().len(), 1, "dragstart once");
    assert_eq!(over.borrow().len(), 1, "dragover once per element entered");
    let dropped = dropped.borrow();
    assert_eq!(dropped.len(), 1);
    let [card, bin] = ids;
    assert_eq!(dropped[0].target, bin);
    assert_eq!(
        dropped[0].kind,
        DomEventKind::Drop {
            paths: Vec::new(),
            dragged: Some(card),
        }
    );
    let selected = vcx.read(|cx| page.read(cx).selected_text(cx));
    assert_eq!(selected, None, "dragging an element selects no text");
}

#[test]
fn a_press_on_plain_content_does_not_start_a_drag() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<div id=a>text</div><div id=b></div>",
        "#a,#b{height:50px}",
    );
    let dropped = record(&page, vcx, "drop", "#b");
    vcx.simulate_mouse_down(
        point(px(5.0), px(10.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx.simulate_mouse_move(
        point(px(5.0), px(30.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx.simulate_mouse_move(
        point(px(5.0), px(70.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    let active = vcx.read(gpui::App::has_active_drag);
    vcx.simulate_mouse_up(
        point(px(5.0), px(70.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert!(!active, "no drag is running");
    assert!(dropped.borrow().is_empty());
}

#[test]
fn files_dropped_from_the_system_reach_the_drop_handlers_with_their_paths() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, "<div id=zone></div>", "#zone{height:200px}");
    let dropped = record(&page, vcx, "drop", "#zone");
    let paths = ExternalPaths(vec!["/tmp/a.txt".into(), "/tmp/b.png".into()].into());
    let at = point(px(20.0), px(20.0));
    vcx.simulate_event(FileDropEvent::Entered {
        position: at,
        paths,
    });
    vcx.simulate_event(FileDropEvent::Pending { position: at });
    vcx.simulate_event(FileDropEvent::Submit { position: at });
    let dropped = dropped.borrow();
    assert_eq!(dropped.len(), 1, "{dropped:?}");
    assert_eq!(
        dropped[0].kind,
        DomEventKind::Drop {
            paths: vec!["/tmp/a.txt".into(), "/tmp/b.png".into()],
            dragged: None,
        }
    );
}
