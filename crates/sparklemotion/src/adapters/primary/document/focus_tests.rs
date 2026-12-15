//! Keyboard focus on a document beside a native focusable view, on GPUI's test platform.

#![expect(
    clippy::literal_string_with_formatting_args,
    reason = "CSS braces in test pages look like format arguments"
)]

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement, Modifiers,
    ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext, Window, div, point,
    px,
};

use super::{HtmlDocument, Sizing};
use crate::domain::element_state::ElementState;
use crate::domain::ids::NodeId;

mod native {
    #![expect(
        clippy::derive_partial_eq_without_eq,
        reason = "GPUI's actions! macro derives PartialEq only"
    )]
    gpui::actions!(shell, [NativeTab, NativeTabBack]);
}
use native::{NativeTab, NativeTabBack};

/// A native focusable box above the document.
struct Shell {
    native: FocusHandle,
    page: Entity<HtmlDocument>,
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .on_action(|_: &NativeTab, window, cx| window.focus_next(cx))
            .on_action(|_: &NativeTabBack, window, cx| window.focus_prev(cx))
            .child(div().h(px(20.0)).track_focus(&self.native))
            .child(div().min_h_0().flex_1().child(self.page.clone()))
    }
}

const PAGE: &str = "<div id=group><a id=link href=#x>link</a><button id=first tabindex=1>first</button></div>\
    <span id=plain>text</span><button id=skip tabindex=-1>skip</button><button id=last>last</button>\
    <button id=off disabled>off</button>";

fn open(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    cx.update(|cx| {
        cx.bind_keys([
            gpui::KeyBinding::new("tab", NativeTab, None),
            gpui::KeyBinding::new("shift-tab", NativeTabBack, None),
        ]);
    });
    let (shell, vcx) = cx.add_window_view(|window, cx| {
        let page = HtmlDocument::new(
            PAGE,
            "html,body{margin:0}button,a{display:block;height:20px}",
            cx,
        )
        .expect("parses");
        let native = cx.focus_handle().tab_stop(true);
        window.focus(&native, cx);
        Shell {
            native,
            page: cx.new(|_| page.sizing(Sizing::Fill)),
        }
    });
    vcx.update(|window, _| window.activate_window());
    vcx.run_until_parked();
    (shell, vcx)
}

fn node(shell: &Entity<Shell>, vcx: &mut VisualTestContext, id: &str) -> NodeId {
    vcx.update(|_, cx| {
        let handle = shell.read(cx).page.read(cx).handle();
        handle
            .query_selector(cx, &format!("#{id}"))
            .expect("parses")
            .expect("found")
    })
}

fn focused(shell: &Entity<Shell>, vcx: &mut VisualTestContext) -> Option<NodeId> {
    vcx.update(|_, cx| shell.read(cx).page.read(cx).focused(cx))
}

fn state(
    shell: &Entity<Shell>,
    vcx: &mut VisualTestContext,
    id: &str,
    state: ElementState,
) -> bool {
    let node = node(shell, vcx, id);
    vcx.update(|_, cx| {
        let handle = shell.read(cx).page.read(cx).handle();
        handle
            .read(cx, |doc| doc.has_state(node, state))
            .expect("an element")
    })
}

#[test]
fn tab_moves_through_the_document_in_tab_order_and_back_out() {
    let mut cx = TestAppContext::single();
    let (shell, vcx) = open(&mut cx);
    let [first, link, last] = ["first", "link", "last"].map(|id| node(&shell, vcx, id));
    let native = vcx.update(|window, cx| shell.read(cx).native.is_focused(window));
    assert!(native, "the native view starts focused");

    vcx.simulate_keystrokes("tab");
    assert_eq!(focused(&shell, vcx), Some(first), "tabindex=1 comes first");
    assert!(state(&shell, vcx, "first", ElementState::Focus));
    assert!(
        state(&shell, vcx, "first", ElementState::FocusVisible),
        "keyboard focus"
    );
    let within = vcx.update(|_, cx| {
        let handle = shell.read(cx).page.read(cx).handle();
        let group = handle.query_selector(cx, "#group").ok().flatten();
        group.map(|g| {
            handle.read(cx, |doc| {
                doc.attribute(g, "data-sparklemotion-focus-within")
            })
        })
    });
    assert!(
        matches!(within, Some(Ok(Some(_)))),
        ":focus-within reaches the ancestor"
    );

    vcx.simulate_keystrokes("tab");
    assert_eq!(focused(&shell, vcx), Some(link));
    assert!(!state(&shell, vcx, "first", ElementState::Focus));
    vcx.simulate_keystrokes("tab");
    assert_eq!(
        focused(&shell, vcx),
        Some(last),
        "tabindex=-1 and disabled are skipped"
    );

    vcx.simulate_keystrokes("tab");
    assert_eq!(
        focused(&shell, vcx),
        None,
        "past the last stop focus leaves the document"
    );
    let native = vcx.update(|window, cx| shell.read(cx).native.is_focused(window));
    assert!(native, "the native view has focus again");

    vcx.simulate_keystrokes("shift-tab");
    assert_eq!(
        focused(&shell, vcx),
        Some(last),
        "shift-tab from outside lands on the last stop"
    );
    vcx.simulate_keystrokes("shift-tab");
    assert_eq!(focused(&shell, vcx), Some(link));
}

#[test]
fn a_click_focuses_without_focus_visible_and_enter_activates() {
    let mut cx = TestAppContext::single();
    let (shell, vcx) = open(&mut cx);
    let clicks = Rc::new(Cell::new(0));
    let count = Rc::clone(&clicks);
    vcx.update(|_, cx| {
        let page = shell.read(cx).page.clone();
        page.update(cx, |page, cx| {
            page.on_click("#last", move |_, _, _| count.set(count.get() + 1), cx)
        })
    })
    .expect("a valid selector");
    // Below the 20px native bar: #link and #first, the 18px line of #plain, then #skip and
    // #last. Buttons are 24px tall here (`button` box-sizing is a known gap; Chrome makes them
    // 20px), so #last spans 86 to 110, and 78 to 98 once they are fixed. 92 is in both.
    vcx.simulate_click(point(px(10.0), px(20.0 + 92.0)), Modifiers::default());
    let last = node(&shell, vcx, "last");
    assert_eq!(focused(&shell, vcx), Some(last));
    assert!(state(&shell, vcx, "last", ElementState::Focus));
    assert!(
        !state(&shell, vcx, "last", ElementState::FocusVisible),
        "a click is not keyboard focus"
    );
    assert_eq!(clicks.get(), 1);
    vcx.simulate_keystrokes("enter");
    assert_eq!(clicks.get(), 2, "enter clicks the focused button");
    // A click on plain text focuses nothing.
    vcx.simulate_click(point(px(10.0), px(20.0 + 45.0)), Modifiers::default());
    assert_eq!(focused(&shell, vcx), None);
}

#[test]
fn arrow_and_page_keys_scroll_the_focused_document_without_a_resolve() {
    let mut cx = TestAppContext::single();
    let (shell, vcx) = cx.add_window_view(|_, cx| {
        let page = HtmlDocument::new(
            "<div id=tall></div>",
            "html,body{margin:0}#tall{height:3000px}",
            cx,
        )
        .expect("parses");
        Shell {
            native: cx.focus_handle(),
            page: cx.new(|_| page.sizing(Sizing::Fill)),
        }
    });
    vcx.update(|window, _| window.activate_window());
    vcx.run_until_parked();
    // Clicking the page focuses it, so its keys apply.
    vcx.simulate_click(point(px(10.0), px(50.0)), Modifiers::default());
    let scroll = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| {
            let page = shell.read(cx).page.read(cx);
            page.handle().read(cx, |doc| doc.viewport_scroll().y.0)
        })
    };
    let resolves = vcx.update(|_, cx| {
        let page = shell.read(cx).page.clone();
        page.read(cx).stats(cx).present.resolves
    });
    vcx.simulate_keystrokes("down down");
    assert_eq!(scroll(vcx), 80.0);
    vcx.simulate_keystrokes("end");
    let bottom = scroll(vcx);
    assert!(bottom > 1500.0, "the end of the page: {bottom}");
    vcx.simulate_keystrokes("home");
    assert_eq!(scroll(vcx), 0.0);
    let after = vcx.update(|_, cx| {
        let page = shell.read(cx).page.clone();
        page.read(cx).stats(cx).present.resolves
    });
    assert_eq!(after, resolves, "keyboard scrolling runs no resolve");
}
