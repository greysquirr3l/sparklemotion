//! The three CSS guides, as documents: what a reader sees when they scroll, type and click.
//!
//! The guides are the three files in `~/Projects` named `modern_html5_css_*.md`. Their HTML
//! and CSS are here as they are written, so the tests check the pattern and not a rewrite of
//! it. The pixel comparisons with Chrome live in the conformance crate's `recipes/` fixtures.

#![expect(
    clippy::literal_string_with_formatting_args,
    reason = "CSS braces in test pages look like format arguments"
)]

use std::time::Duration;

use gpui::{
    AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render,
    Styled as _, TestAppContext, VisualTestContext, Window, div, point, px,
};

use super::{HtmlDocument, Sizing};
use crate::domain::element_state::ElementState;
use crate::domain::geometry::{Point, Px};
use crate::domain::ids::NodeId;

struct Shell {
    page: Entity<HtmlDocument>,
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div().size_full().child(self.page.clone())
    }
}

/// A window showing `html` styled by `css`, its first frame painted.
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
    vcx.update(|window, _| window.activate_window());
    vcx.run_until_parked();
    let page = vcx.read(|cx| shell.read(cx).page.clone());
    (page, vcx)
}

/// The element the selector names.
fn node(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, selector: &str) -> NodeId {
    vcx.read(|cx| {
        page.read(cx)
            .handle()
            .query_selector(cx, selector)
            .expect("parses")
            .expect("found")
    })
}

/// Every element the selector names.
fn nodes(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, selector: &str) -> Vec<NodeId> {
    vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| doc.query_selector_all(selector))
            .expect("parses")
    })
}

/// The height of the element's border box.
fn height(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, id: NodeId) -> f32 {
    vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| doc.rect_of(id))
            .expect("laid out")
            .size
            .height
            .0
    })
}

/// A computed style of the element, as the cascade resolved it.
fn style(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, id: NodeId, property: &str) -> String {
    vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| doc.computed_style(id, property))
            .expect("an element")
    })
}

/// An attribute of the element.
fn attribute(
    page: &Entity<HtmlDocument>,
    vcx: &VisualTestContext,
    id: NodeId,
    name: &str,
) -> Option<String> {
    vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| doc.attribute(id, name))
            .expect("an element")
    })
}

/// Draws a frame with the clock moved on, so a transition or an animation settles.
fn advance(vcx: &mut VisualTestContext, ms: u64) {
    vcx.executor().advance_clock(Duration::from_millis(ms));
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
}

/// Scrolls the container the node is by `offset` pixels.
fn scroll(
    page: &Entity<HtmlDocument>,
    vcx: &mut VisualTestContext,
    container: NodeId,
    offset: f32,
) {
    vcx.update(|_, cx| {
        page.update(cx, |page, cx| {
            page.scroll_to(container, Point::new(Px(0.0), Px(offset)), cx);
        });
    });
    advance(vcx, 500);
}

/// A click at a point of the page.
fn click(vcx: &mut VisualTestContext, x: f32, y: f32) {
    vcx.simulate_click(point(px(x), px(y)), Modifiers::default());
    vcx.run_until_parked();
}

/// The value the text field holds.
fn value(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, id: NodeId) -> String {
    vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| doc.text_field(id))
            .expect("a field")
            .value
    })
}

const HEADER_HTML: &str = "<div class=\"scroller\">\n  <header class=\"appbar\">\n    <h1>Messages</h1>\n  </header>\n\n  <main class=\"content\">\n    <p>Paragraph 0, long enough that the container really scrolls.</p>\n    <p>Paragraph 1, long enough that the container really scrolls.</p>\n    <p>Paragraph 2, long enough that the container really scrolls.</p>\n    <p>Paragraph 3, long enough that the container really scrolls.</p>\n    <p>Paragraph 4, long enough that the container really scrolls.</p>\n    <p>Paragraph 5, long enough that the container really scrolls.</p>\n    <p>Paragraph 6, long enough that the container really scrolls.</p>\n    <p>Paragraph 7, long enough that the container really scrolls.</p>\n    <p>Paragraph 8, long enough that the container really scrolls.</p>\n    <p>Paragraph 9, long enough that the container really scrolls.</p>\n    <p>Paragraph 10, long enough that the container really scrolls.</p>\n    <p>Paragraph 11, long enough that the container really scrolls.</p>\n    <p>Paragraph 12, long enough that the container really scrolls.</p>\n    <p>Paragraph 13, long enough that the container really scrolls.</p>\n    <p>Paragraph 14, long enough that the container really scrolls.</p>\n    <p>Paragraph 15, long enough that the container really scrolls.</p>\n    <p>Paragraph 16, long enough that the container really scrolls.</p>\n    <p>Paragraph 17, long enough that the container really scrolls.</p>\n    <p>Paragraph 18, long enough that the container really scrolls.</p>\n    <p>Paragraph 19, long enough that the container really scrolls.</p>\n    <p>Paragraph 20, long enough that the container really scrolls.</p>\n    <p>Paragraph 21, long enough that the container really scrolls.</p>\n    <p>Paragraph 22, long enough that the container really scrolls.</p>\n    <p>Paragraph 23, long enough that the container really scrolls.</p>\n    <p>Paragraph 24, long enough that the container really scrolls.</p>\n    <p>Paragraph 25, long enough that the container really scrolls.</p>\n    <p>Paragraph 26, long enough that the container really scrolls.</p>\n    <p>Paragraph 27, long enough that the container really scrolls.</p>\n    <p>Paragraph 28, long enough that the container really scrolls.</p>\n    <p>Paragraph 29, long enough that the container really scrolls.</p>\n    <p>Paragraph 30, long enough that the container really scrolls.</p>\n    <p>Paragraph 31, long enough that the container really scrolls.</p>\n    <p>Paragraph 32, long enough that the container really scrolls.</p>\n    <p>Paragraph 33, long enough that the container really scrolls.</p>\n    <p>Paragraph 34, long enough that the container really scrolls.</p>\n    <p>Paragraph 35, long enough that the container really scrolls.</p>\n    <p>Paragraph 36, long enough that the container really scrolls.</p>\n    <p>Paragraph 37, long enough that the container really scrolls.</p>\n    <p>Paragraph 38, long enough that the container really scrolls.</p>\n    <p>Paragraph 39, long enough that the container really scrolls.</p>\n    <p>Paragraph 40, long enough that the container really scrolls.</p>\n    <p>Paragraph 41, long enough that the container really scrolls.</p>\n    <p>Paragraph 42, long enough that the container really scrolls.</p>\n    <p>Paragraph 43, long enough that the container really scrolls.</p>\n    <p>Paragraph 44, long enough that the container really scrolls.</p>\n    <p>Paragraph 45, long enough that the container really scrolls.</p>\n    <p>Paragraph 46, long enough that the container really scrolls.</p>\n    <p>Paragraph 47, long enough that the container really scrolls.</p>\n    <p>Paragraph 48, long enough that the container really scrolls.</p>\n    <p>Paragraph 49, long enough that the container really scrolls.</p>\n    <p>Paragraph 50, long enough that the container really scrolls.</p>\n    <p>Paragraph 51, long enough that the container really scrolls.</p>\n    <p>Paragraph 52, long enough that the container really scrolls.</p>\n    <p>Paragraph 53, long enough that the container really scrolls.</p>\n    <p>Paragraph 54, long enough that the container really scrolls.</p>\n    <p>Paragraph 55, long enough that the container really scrolls.</p>\n    <p>Paragraph 56, long enough that the container really scrolls.</p>\n    <p>Paragraph 57, long enough that the container really scrolls.</p>\n    <p>Paragraph 58, long enough that the container really scrolls.</p>\n    <p>Paragraph 59, long enough that the container really scrolls.</p>\n  </main>\n</div>";
const HEADER_CSS: &str = "html, body { margin: 0 }\n.scroller {\n  height: 100dvh;\n  overflow-y: auto;\n  scroll-timeline-name: --page;\n  background: #ffffff;\n}\n.appbar {\n  position: sticky;\n  top: 0;\n  z-index: 10;\n  box-sizing: border-box;\n  height: 152px;\n  display: grid;\n  align-content: end;\n  padding: 16px;\n  font-size: 32px;\n  background: #ffffff;\n\n  animation: collapse linear both;\n  animation-timeline: --page;\n  animation-range: 0 100px;\n}\n.appbar h1 {\n  margin: 0;\n  font-size: inherit;\n  font-weight: 500;\n  line-height: 1.2;\n}\n.content {\n  padding: 16px;\n}\n@keyframes collapse {\n  to {\n    height: 64px;\n    font-size: 22px;\n    background: #e9eef6;\n  }\n}";
const FIELD_HTML: &str = "<div class=\"field\">\n  <label for=\"username\">Username</label>\n  <input id=\"username\" type=\"text\" placeholder=\" \" />\n</div>";
const FIELD_CSS: &str = ".field {\n  position: relative;\n  background: #e2e2e9;\n  border-radius: 4px 4px 0 0;\n  box-shadow: inset 0 -1px 0 #44474e;\n}\n.field input {\n  width: 100%;\n  box-sizing: border-box;\n  border: none;\n  outline: none;\n  background: transparent;\n  padding: 24px 16px 8px;\n  font-size: 16px;\n}\n.field label {\n  position: absolute;\n  left: 16px;\n  top: 18px;\n  color: #44474e;\n  font-size: 16px;\n  pointer-events: none;\n  transition: translate 0.2s, font-size 0.2s, color 0.2s;\n}\n.field:focus-within label,\n.field:has(input:not(:placeholder-shown)) label {\n  translate: 0 -10px;\n  font-size: 12px;\n}\n.field:focus-within label {\n  color: #415f91;\n}\n.field::after {\n  content: \"\";\n  position: absolute;\n  inset: auto 0 0;\n  height: 2px;\n  background: #415f91;\n  scale: 0 1;\n  transform-origin: center;\n  transition: scale 0.25s;\n}\n.field:focus-within::after {\n  scale: 1;\n}";
const SPLIT_HTML: &str = "<div class=\"split\">\n  <button type=\"button\">Save</button>\n  <button type=\"button\" popovertarget=\"m\" class=\"chev\" aria-label=\"More save options\">&#8604;</button>\n</div>\n\n<div id=\"m\" popover class=\"menu\">\n  <button type=\"button\">Save as draft</button>\n  <button type=\"button\">Save &amp; publish</button>\n  <button type=\"button\">Export copy</button>\n</div>";
const SPLIT_CSS: &str = "html, body { margin: 0; padding: 8px }\n.split {\n  display: inline-flex;\n  gap: 2px;\n  anchor-name: --split;\n}\n.split button {\n  border: none;\n  background: #415f91;\n  color: #ffffff;\n  font-size: 14px;\n  font-weight: 500;\n  height: 40px;\n  padding: 0 20px;\n  cursor: pointer;\n  transition: background-color 0.2s, border-radius 0.2s;\n}\n.split button:first-child {\n  border-radius: 20px 4px 4px 20px;\n}\n.split .chev {\n  padding: 0 14px;\n  border-radius: 4px 20px 20px 4px;\n  transition: rotate 0.2s ease, background-color 0.2s;\n}\n.split button:hover {\n  background: color-mix(in srgb, #415f91, white 8%);\n}\n.menu {\n  inset: auto;\n  position-anchor: --split;\n  top: anchor(bottom);\n  left: anchor(left);\n  margin: 4px 0 0;\n  border-radius: 4px 4px 20px 20px;\n  border: none;\n  padding: 6px;\n  min-width: anchor-size(width);\n  background: #f0f2f8;\n  box-shadow: 0 4px 12px rgb(0 0 0 / 0.14);\n}\n.menu button {\n  display: block;\n  width: 100%;\n  text-align: left;\n  border: none;\n  background: transparent;\n  padding: 10px 14px;\n  border-radius: 12px;\n  font-size: 14px;\n  color: #1a1c20;\n  cursor: pointer;\n}\n.split:has(+ :popover-open) .chev {\n  rotate: 180deg;\n}";

#[test]
fn recipes_the_collapsing_header_collapses_as_the_page_scrolls() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, HEADER_HTML, HEADER_CSS);
    let scroller = node(&page, vcx, ".scroller");
    let bar = node(&page, vcx, ".appbar");
    assert_eq!(height(&page, vcx, bar), 152.0, "the tall bar");
    assert_eq!(style(&page, vcx, bar, "background-color"), "rgb(255, 255, 255)");

    scroll(&page, vcx, scroller, 50.0);
    assert_eq!(
        height(&page, vcx, bar),
        108.0,
        "half way: the keyframe interpolates the height"
    );

    scroll(&page, vcx, scroller, 100.0);
    assert_eq!(height(&page, vcx, bar), 64.0, "the short bar");
    assert_eq!(
        style(&page, vcx, bar, "background-color"),
        "rgb(233, 238, 246)",
        "and the container tint"
    );

    scroll(&page, vcx, scroller, 200.0);
    assert_eq!(
        height(&page, vcx, bar),
        64.0,
        "past the range the bar stays short"
    );
}

#[test]
fn recipes_the_collapsing_header_title_shrinks_with_the_bar() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, HEADER_HTML, HEADER_CSS);
    let scroller = node(&page, vcx, ".scroller");
    let title = node(&page, vcx, ".appbar h1");
    assert_eq!(style(&page, vcx, title, "font-size"), "32px");
    scroll(&page, vcx, scroller, 100.0);
    assert_eq!(style(&page, vcx, title, "font-size"), "22px");
}

#[test]
fn recipes_the_floating_label_rises_when_the_field_has_the_focus() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, FIELD_HTML, FIELD_CSS);
    let input = node(&page, vcx, "#username");
    let label = node(&page, vcx, ".field label");
    assert_eq!(style(&page, vcx, label, "font-size"), "16px");
    assert_eq!(style(&page, vcx, label, "translate"), "none");

    vcx.update(|_, cx| {
        page.update(cx, |page, cx| {
            let handle = page.handle();
            handle
                .update(cx, |doc| {
                    doc.set_state(input, ElementState::Focus, true)
                })
                .expect("focuses");
        });
    });
    advance(vcx, 500);
    assert_eq!(style(&page, vcx, label, "font-size"), "12px");
    assert_eq!(style(&page, vcx, label, "translate"), "0px -10px");
}

#[test]
fn recipes_a_typed_field_keeps_its_text_and_floats_its_label() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, FIELD_HTML, FIELD_CSS);
    let input = node(&page, vcx, "#username");
    let label = node(&page, vcx, ".field label");
    assert_eq!(style(&page, vcx, label, "font-size"), "16px");

    vcx.update(|_, cx| {
        page.update(cx, |page, cx| {
            let handle = page.handle();
            handle
                .update(cx, |doc| {
                    doc.set_state(input, ElementState::Focus, true)
                })
                .expect("focuses");
            handle
                .update(cx, |doc| {
                    doc.edit_text(
                        input,
                        ohmy::adapters::secondary::engine::TextEdit::Insert("nick".to_owned()),
                    )
                })
                .expect("types");
        });
    });
    advance(vcx, 500);
    assert_eq!(value(&page, vcx, input), "nick");
    assert_eq!(
        style(&page, vcx, label, "font-size"),
        "12px",
        "a field with the focus floats its label"
    );
}

#[test]
fn recipes_the_floating_label_field_takes_the_keyboard() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, FIELD_HTML, FIELD_CSS);
    let input = node(&page, vcx, "#username");
    vcx.update(|window, cx| {
        let focus = page.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    vcx.simulate_keystrokes("tab");
    vcx.run_until_parked();
    assert_eq!(
        vcx.read(|cx| page.read(cx).focused(cx)),
        Some(input),
        "tab reaches the field"
    );
    vcx.simulate_input("nick");
    vcx.run_until_parked();
    assert_eq!(value(&page, vcx, input), "nick");
    vcx.simulate_keystrokes("backspace");
    vcx.run_until_parked();
    assert_eq!(
        value(&page, vcx, input),
        "nic",
        "a key edits the field"
    );
}

#[test]
fn recipes_the_split_button_opens_its_menu_and_turns_its_chevron() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, SPLIT_HTML, SPLIT_CSS);
    let chevron = node(&page, vcx, ".chev");
    let menu = node(&page, vcx, "#m");
    let open = |page: &Entity<HtmlDocument>, vcx: &VisualTestContext| {
        vcx.read(|cx| {
            page.read(cx)
                .handle()
                .read(cx, |doc| doc.is_popover_open(menu))
        })
    };
    assert!(!open(&page, vcx), "the menu starts closed");
    let chevron_rect = vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| doc.rect_of(chevron))
            .expect("laid out")
    });
    click(
        vcx,
        chevron_rect.origin.x.0 + chevron_rect.size.width.0 / 2.0,
        chevron_rect.origin.y.0 + chevron_rect.size.height.0 / 2.0,
    );
    assert!(open(&page, vcx), "the chevron opens the menu");
    let turn = vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| doc.transform_of(chevron))
            .expect("styled")
            .map_or(0.0, |m| m.b.atan2(m.a).to_degrees().abs())
    });
    assert!((turn - 180.0).abs() < 0.01, "the chevron turns: {turn}");
}

#[test]
fn recipes_the_split_button_menu_sits_under_its_anchor() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, SPLIT_HTML, SPLIT_CSS);
    let split = node(&page, vcx, ".split");
    let chevron = node(&page, vcx, ".chev");
    let menu = node(&page, vcx, "#m");
    let chevron_rect = vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| doc.rect_of(chevron))
            .expect("laid out")
    });
    click(
        vcx,
        chevron_rect.origin.x.0 + chevron_rect.size.width.0 / 2.0,
        chevron_rect.origin.y.0 + chevron_rect.size.height.0 / 2.0,
    );
    let (split_rect, menu_rect) = vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| {
                (
                    doc.rect_of(split).expect("laid out"),
                    doc.rect_of(menu).expect("laid out"),
                )
            })
    });
    assert_eq!(menu_rect.origin.x, split_rect.origin.x, "at the anchor's left");
    assert_eq!(
        menu_rect.origin.y.0,
        split_rect.bottom().0 + 4.0,
        "under it, after the margin"
    );
    assert!(
        menu_rect.size.width.0 >= split_rect.size.width.0,
        "at least as wide as the anchor"
    );
}

#[test]
fn recipes_the_split_button_menu_closes_on_escape() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, SPLIT_HTML, SPLIT_CSS);
    let chevron = node(&page, vcx, ".chev");
    let menu = node(&page, vcx, "#m");
    let chevron_rect = vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| doc.rect_of(chevron))
            .expect("laid out")
    });
    click(
        vcx,
        chevron_rect.origin.x.0 + chevron_rect.size.width.0 / 2.0,
        chevron_rect.origin.y.0 + chevron_rect.size.height.0 / 2.0,
    );
    assert!(
        vcx.read(|cx| {
            page.read(cx)
                .handle()
                .read(cx, |doc| doc.is_popover_open(menu))
        }),
        "the chevron opens the menu"
    );
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(
        !vcx.read(|cx| {
            page.read(cx)
                .handle()
                .read(cx, |doc| doc.is_popover_open(menu))
        }),
        "escape closes it"
    );
}

#[test]
fn recipes_every_label_is_paired_with_the_field_it_names() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, FIELD_HTML, FIELD_CSS);
    let labels = nodes(&page, vcx, "label");
    assert!(!labels.is_empty(), "the field has a label");
    for label in labels {
        let target = attribute(&page, vcx, label, "for").expect("the label names a field");
        let field = vcx.read(|cx| {
            page.read(cx)
                .handle()
                .query_selector(cx, &format!("#{target}"))
                .expect("parses")
        });
        assert!(field.is_some(), "the field {target:?} is there");
    }
}

#[test]
fn recipes_the_icon_only_trigger_has_an_accessible_name() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, SPLIT_HTML, SPLIT_CSS);
    let chevron = node(&page, vcx, ".chev");
    let name = attribute(&page, vcx, chevron, "aria-label").expect("the trigger is named");
    assert_eq!(name, "More save options");
}

#[test]
fn recipes_every_button_says_what_it_is() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, SPLIT_HTML, SPLIT_CSS);
    let buttons = nodes(&page, vcx, "button");
    assert!(!buttons.is_empty(), "the split button has buttons");
    for button in buttons {
        let kind = attribute(&page, vcx, button, "type").expect("the button says its type");
        assert_eq!(kind, "button", "a button in a form is not a submit");
    }
}

#[test]
fn recipes_a_document_can_hide_its_scrollbars_for_a_browser_comparison() {
    let cx = TestAppContext::single();
    cx.update(|cx| {
        let page = HtmlDocument::new("<p>x</p>", "", cx).expect("parses");
        assert!(page.has_scrollbars(), "a document paints its scrollbars");
        assert!(
            !page.scrollbars(false).has_scrollbars(),
            "a host that draws its own, or a browser that hides its, turns them off"
        );
    });
}
