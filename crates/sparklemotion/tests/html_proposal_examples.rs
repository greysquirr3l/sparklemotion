//! Every code example from the `gpui_html` proposal (zed-industries/zed
//! discussion #62629), with the `html!` input copied exactly as written. Only
//! the free variables (`count`, `save`, `image_source`, `handler`, `rows`,
//! `Button`, and so on) are supplied here. Each example is compiled and
//! rendered in GPUI's headless test window.

use gpui::{
    AnyElement, App, Context, IntoElement, MouseButton, MouseDownEvent, ObjectFit, RenderOnce,
    SharedString, TestAppContext, VisualTestContext, Window, div, prelude::*, red,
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

const fn save(_cx: &mut App) {}

/// Stand-in for the proposal's `Button`: takes `label` and `disabled`.
#[derive(IntoElement)]
struct Button {
    id: SharedString,
    label: SharedString,
    disabled: bool,
}

impl Button {
    fn new(id: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: SharedString::default(),
            disabled: false,
        }
    }

    fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }

    const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let _ = (self.id, self.disabled);
        div().child(self.label)
    }
}

struct Row {
    id: u64,
    label: String,
}

fn rows() -> Vec<Row> {
    (1..=3)
        .map(|id| Row {
            id,
            label: format!("row {id}"),
        })
        .collect()
}

#[gpui::test]
fn html_proposal_motivation(cx: &mut TestAppContext) {
    let fluent = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(div().id("save").on_click(|_, _, cx| save(cx)).child("Save"));
    let _ = fluent;

    let _cx = mount(cx, || {
        html! {
            <div flex flex_col gap_2>
                <div id={"save"} on_click={|_, _, cx| save(cx)}>
                    "Save"
                </div>
            </div>
        }
        .into_any_element()
    });
}

#[gpui::test]
fn html_proposal_intrinsic_elements(cx: &mut TestAppContext) {
    let count = 3;
    let image_source = "missing.png";
    let _cx = mount(cx, move || {
        html! {
            <div flex flex_col gap_2>
                <text>{format!("Count: {count}")}</text>
                <svg path={"icons/add.svg"} />
                <img source={image_source} object_fit={ObjectFit::Cover} />
            </div>
        }
        .into_any_element()
    });
}

#[gpui::test]
fn html_proposal_fluent_attributes(cx: &mut TestAppContext) {
    let _cx = mount(cx, || {
        let background = red();
        let handler = |_event: &MouseDownEvent, _window: &mut Window, _cx: &mut App| {};
        html! {
            <div
                id={"button"}
                flex
                bg={background}
                on_mouse_down(MouseButton::Left, handler)
            />
        }
        .into_any_element()
    });

    let background = red();
    let handler = |_event: &MouseDownEvent, _window: &mut Window, _cx: &mut App| {};
    let lowered = div()
        .id("button")
        .flex()
        .bg(background)
        .on_mouse_down(MouseButton::Left, handler);
    let _ = lowered;
}

#[gpui::test]
fn html_proposal_text_and_expression_children(cx: &mut TestAppContext) {
    let _cx = mount(cx, || {
        let custom_element = div();
        let dynamic_text = "dynamic";
        html! {
            <div>
                "Accessible literal text"
                {custom_element}
                <text>{dynamic_text}</text>
            </div>
        }
        .into_any_element()
    });
}

#[gpui::test]
fn html_proposal_conditional_and_repeated_children(cx: &mut TestAppContext) {
    for (show_details, hint) in [(true, Some("a hint")), (false, None)] {
        let _cx = mount(cx, move || {
            let details = "some details";
            let rows = rows();
            html! {
                <div>
                    {if show_details {
                        <text>{details}</text>
                    } else {
                        "No details"
                    }}

                    {if let Some(hint) = hint {
                        <text>{hint}</text>
                    } else {
                        <div />
                    }}

                    {for row in rows {
                        <div key={row.id}>
                            <text>{row.label}</text>
                        </div>
                    }}
                </div>
            }
            .into_any_element()
        });
    }
}

#[gpui::test]
fn html_proposal_existing_components(cx: &mut TestAppContext) {
    let is_disabled = false;
    let _cx = mount(cx, move || {
        html! {
            <@{Button::new("save")}
                label={"Save"}
                disabled={is_disabled}
            />
        }
        .into_any_element()
    });

    let _cx = mount(cx, || {
        html! {
            <div>{Button::new("save")}</div>
        }
        .into_any_element()
    });
}

/// The proposal's hand-written "Expansion model" block, compiled as written.
/// It shows the intended semantics only. The macro's real output differs in
/// paths, hygiene and an extra nested block; the
/// `proposal_expansion_model_input` snapshot in `sparklemotion_macros` pins that output.
#[gpui::test]
fn html_proposal_expansion_model(cx: &mut TestAppContext) {
    for show_details in [true, false] {
        let _cx = mount(cx, move || {
            let details = "some details";
            let expanded = {
                use ::gpui::prelude::*;

                let mut element = ::gpui::div().flex();

                if show_details {
                    ::gpui::ParentElement::extend(
                        &mut element,
                        ::core::iter::once(::gpui::IntoElement::into_any_element(::gpui::text!(
                            details
                        ))),
                    );
                } else {
                    ::gpui::ParentElement::extend(
                        &mut element,
                        ::core::iter::once(::gpui::IntoElement::into_any_element(::gpui::text!(
                            "No details"
                        ))),
                    );
                }

                element
            };
            expanded.into_any_element()
        });
    }
}
