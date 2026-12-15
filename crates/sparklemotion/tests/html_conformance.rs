//! Every example form from the `gpui_html` proposal, compiled unchanged and
//! rendered in GPUI's headless test window. Tests carry an `html_` prefix so
//! `cargo test -p sparklemotion --no-default-features html` selects them.
//!
//! A probe `debug_selector` on each element lets the tests check that a node
//! made it through layout and paint.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use gpui::{
    AnyElement, Context, Element, ElementId, Modifiers, TestAppContext, VisualTestContext, Window,
    div, prelude::*, px,
};
use sparklemotion::html;

struct Probe(Box<dyn Fn() -> AnyElement>);

impl Render for Probe {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        (self.0)()
    }
}

fn mount(
    cx: &mut TestAppContext,
    build: impl Fn() -> AnyElement + 'static,
) -> &mut VisualTestContext {
    let (_view, cx) = cx.add_window_view(|_window, _cx| Probe(Box::new(build)));
    cx.run_until_parked();
    cx
}

#[gpui::test]
fn html_intrinsic_tags_render(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        html! {
            <div debug_selector(|| "root".to_string()) w={px(200.)} h={px(100.)} flex flex_col>
                <svg path="icons/check.svg" size_4 debug_selector(|| "svg".to_string()) />
                <img source={"missing.png"} size_4 debug_selector(|| "img".to_string()) />
                <text>"plain text"</text>
                <text>{format!("{} items", 3)}</text>
            </div>
        }
        .into_any_element()
    });
    assert!(cx.debug_bounds("root").is_some());
    assert!(cx.debug_bounds("svg").is_some());
    assert!(cx.debug_bounds("img").is_some());
}

#[gpui::test]
fn html_attribute_forms_render(cx: &mut TestAppContext) {
    let enabled = true;
    let cx = mount(cx, move || {
        html! {
            <div
                debug_selector(|| "forms".to_string())
                flex
                w={px(120.)}
                h(px(30.))
                opacity=0.5
                when(enabled, |this| this.p_2().m_1())
            />
        }
        .into_any_element()
    });
    assert!(cx.debug_bounds("forms").is_some());
}

#[gpui::test]
fn html_attributes_keep_source_order_around_id(cx: &mut TestAppContext) {
    let clicks = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&clicks);
    let cx = mount(cx, move || {
        let counter = Arc::clone(&counter);
        html! {
            <div
                flex
                w={px(80.)}
                h={px(40.)}
                debug_selector(|| "button".to_string())
                id={"save"}
                on_click(move |_event, _window, _cx| {
                    counter.fetch_add(1, Ordering::SeqCst);
                })
            >
                "Save"
            </div>
        }
        .into_any_element()
    });
    let Some(bounds) = cx.debug_bounds("button") else {
        unreachable!("button was not painted");
    };
    cx.simulate_click(bounds.center(), Modifiers::none());
    assert_eq!(clicks.load(Ordering::SeqCst), 1);
}

#[gpui::test]
fn html_children_literal_braced_and_nested(cx: &mut TestAppContext) {
    let label = "from a variable";
    let cx = mount(cx, move || {
        html! {
            <div debug_selector(|| "outer".to_string()) flex flex_col w={px(200.)}>
                "bare literal"
                {label}
                {format!("{} + {}", 1, 2)}
                <div debug_selector(|| "inner".to_string()) h={px(10.)}>
                    <div debug_selector(|| "innermost".to_string()) h={px(5.)} />
                </div>
            </div>
        }
        .into_any_element()
    });
    assert!(cx.debug_bounds("outer").is_some());
    assert!(cx.debug_bounds("inner").is_some());
    assert!(cx.debug_bounds("innermost").is_some());
}

#[gpui::test]
fn html_if_else_children(cx: &mut TestAppContext) {
    for (open, present, absent) in [(true, "open", "closed"), (false, "closed", "open")] {
        let cx = mount(cx, move || {
            html! {
                <div flex flex_col w={px(100.)}>
                    {if open {
                        <div debug_selector(|| "open".to_string()) h={px(8.)} />
                    } else {
                        <div debug_selector(|| "closed".to_string()) h={px(8.)} />
                    }}
                </div>
            }
            .into_any_element()
        });
        assert!(
            cx.debug_bounds(present).is_some(),
            "{present} for open={open}"
        );
        assert!(
            cx.debug_bounds(absent).is_none(),
            "{absent} for open={open}"
        );
    }
}

#[gpui::test]
fn html_if_let_and_else_if_children(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        let user: Option<&str> = Some("ada");
        let guest = false;
        html! {
            <div flex flex_col w={px(100.)}>
                {if let Some(name) = user {
                    <div debug_selector(|| "user".to_string()) h={px(8.)}>{name}</div>
                } else if guest {
                    "guest"
                } else {
                    "nobody"
                }}
            </div>
        }
        .into_any_element()
    });
    assert!(cx.debug_bounds("user").is_some());
}

#[gpui::test]
fn html_for_repeats_children(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        html! {
            <div flex flex_col w={px(100.)}>
                {for index in 0..3_u64 {
                    <div
                        key={index}
                        debug_selector(move || format!("row-{index}"))
                        h={px(8.)}
                    >
                        {index.to_string()}
                    </div>
                }}
            </div>
        }
        .into_any_element()
    });
    for index in 0..3 {
        let selector: &'static str = ["row-0", "row-1", "row-2"][index];
        assert!(cx.debug_bounds(selector).is_some(), "{selector}");
    }
}

#[gpui::test]
fn html_dynamic_tags_take_attributes_and_children(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        html! {
            <div flex flex_col w={px(100.)}>
                <@{div()} debug_selector(|| "dynamic".to_string()) h={px(8.)}>
                    "inside"
                </@>
                <@{div().h(px(4.)).debug_selector(|| "self-closing".to_string())} />
            </div>
        }
        .into_any_element()
    });
    assert!(cx.debug_bounds("dynamic").is_some());
    assert!(cx.debug_bounds("self-closing").is_some());
}

#[gpui::test]
fn html_repeated_dynamic_tags_need_keys_but_distinct_tags_do_not(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        html! {
            <div flex flex_col w={px(100.)}>
                <@{div().h(px(4.)).debug_selector(|| "first".to_string())} />
                <@{div().h(px(4.)).debug_selector(|| "second".to_string())} />
                {for key in ["a", "b"] {
                    <@{div().h(px(4.)).debug_selector(move || format!("keyed-{key}"))} key={key} />
                }}
            </div>
        }
        .into_any_element()
    });
    for selector in ["first", "second", "keyed-a", "keyed-b"] {
        assert!(cx.debug_bounds(selector).is_some(), "{selector}");
    }
}

#[gpui::test]
fn html_root_keeps_its_concrete_type(_cx: &mut TestAppContext) {
    let plain: gpui::Div = html! { <div flex /> };
    let _ = plain;
    let stateful: gpui::Stateful<gpui::Div> = html! { <div id={"x"} /> };
    let _ = stateful;
    let keyed = html! { <div key={"k"} /> };
    assert_eq!(keyed.id(), Some(ElementId::from("k")));
}
