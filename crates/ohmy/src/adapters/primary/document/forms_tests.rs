//! Text fields: typing, editing keys, the input method and form events, on GPUI's test platform.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AppContext as _, Context, Entity, EntityInputHandler as _, IntoElement, Modifiers,
    ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext, Window, div, point,
    px,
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

const CSS: &str = "html,body{margin:0}input,textarea{display:block;width:300px;height:30px;\
    font:16px sans-serif;border:0;padding:0;margin:0}";

fn open<'a>(
    cx: &'a mut TestAppContext,
    html: &str,
) -> (Entity<HtmlDocument>, &'a mut VisualTestContext) {
    let html = html.to_owned();
    let (shell, vcx) = cx.add_window_view(move |_, cx| {
        let page = HtmlDocument::new(&html, CSS, cx).expect("parses");
        Shell {
            page: cx.new(|_| page.sizing(Sizing::Fill)),
        }
    });
    vcx.update(|window, _| window.activate_window());
    vcx.run_until_parked();
    let page = vcx.read(|cx| shell.read(cx).page.clone());
    (page, vcx)
}

fn value(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, id: &str) -> String {
    vcx.read(|cx| {
        let handle = page.read(cx).handle();
        let node = handle
            .query_selector(cx, &format!("#{id}"))
            .expect("parses")
            .expect("found");
        handle
            .read(cx, |doc| doc.text_field(node))
            .map(|s| s.value)
            .expect("a field")
    })
}

fn record(page: &Entity<HtmlDocument>, vcx: &mut VisualTestContext) -> Rc<RefCell<Vec<DomEvent>>> {
    let seen: Rc<RefCell<Vec<DomEvent>>> = Rc::default();
    for kind in ["input", "change", "submit"] {
        let sink = Rc::clone(&seen);
        vcx.update(|_, cx| {
            page.update(cx, |page, cx| {
                let handler = move |e: &DomEvent, _: &mut Window, _: &mut gpui::App| {
                    sink.borrow_mut().push(e.clone());
                };
                match kind {
                    "input" => page.on_input("input, textarea", handler, cx),
                    "change" => page.on_change("input, textarea", handler, cx),
                    _ => page.on_submit("form", handler, cx),
                }
            })
        })
        .expect("valid selectors");
    }
    seen
}

fn count(seen: &RefCell<Vec<DomEvent>>, kind: &DomEventKind) -> usize {
    seen.borrow()
        .iter()
        .filter(|e| std::mem::discriminant(&e.kind) == std::mem::discriminant(kind))
        .count()
}

#[test]
fn forms_typing_and_editing_keys_change_the_value() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, "<input id=f>");
    let seen = record(&page, vcx);
    vcx.simulate_click(point(px(5.0), px(10.0)), Modifiers::default());
    vcx.simulate_input("hello world");
    assert_eq!(value(&page, vcx, "f"), "hello world");
    assert_eq!(
        count(&seen, &DomEventKind::Input),
        11,
        "one input event per character"
    );
    vcx.simulate_keystrokes("backspace");
    assert_eq!(value(&page, vcx, "f"), "hello worl");
    vcx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "alt-backspace"
    } else {
        "ctrl-backspace"
    });
    assert_eq!(value(&page, vcx, "f"), "hello ");
    vcx.simulate_keystrokes("shift-left shift-left");
    vcx.simulate_input("X");
    assert_eq!(
        value(&page, vcx, "f"),
        "hellX",
        "typing replaces the selection"
    );
    vcx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    vcx.simulate_input("new");
    assert_eq!(value(&page, vcx, "f"), "new");
    vcx.simulate_keystrokes("space");
    assert_eq!(value(&page, vcx, "f"), "new ", "space types in a field");
}

#[test]
fn forms_the_caret_is_painted_in_caret_color() {
    let mut cx = TestAppContext::single();
    let html = "<style>#f{caret-color:rgb(255,0,0)}</style><input id=f>";
    let (page, vcx) = open(&mut cx, html);
    vcx.simulate_click(point(px(5.0), px(10.0)), Modifiers::default());
    vcx.simulate_input("ab");
    vcx.run_until_parked();
    let red = crate::domain::color::Rgba::srgb8(255, 0, 0, 255);
    let caret = vcx.read(|cx| {
        page.read(cx).handle().frame(cx).is_some_and(|frame| {
            frame.flat.items().iter().any(|i| {
                matches!(i, crate::domain::item::DisplayItem::Fill(f)
                    if f.fill == crate::domain::fill::Fill::Solid(red)
                        && f.shape.rect.size.width.0 <= 2.0)
            })
        })
    });
    assert!(caret, "a thin red caret");
}

#[test]
fn forms_ime_composition_in_japanese() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, "<input id=f value=A>");
    vcx.simulate_click(point(px(200.0), px(10.0)), Modifiers::default());
    vcx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-right"
    } else {
        "end"
    });
    vcx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.replace_and_mark_text_in_range(None, "にほ", Some(2..2), window, cx);
        });
    });
    assert_eq!(value(&page, vcx, "f"), "Aにほ");
    let marked = vcx.update(|window, cx| page.update(cx, |p, cx| p.marked_text_range(window, cx)));
    assert_eq!(marked, Some(1..3), "the composition in UTF-16 units");
    vcx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.replace_and_mark_text_in_range(None, "日本", Some(2..2), window, cx);
            page.replace_text_in_range(None, "日本", window, cx);
        });
    });
    assert_eq!(value(&page, vcx, "f"), "A日本");
    let marked = vcx.update(|window, cx| page.update(cx, |p, cx| p.marked_text_range(window, cx)));
    assert_eq!(marked, None, "committed");
    let bounds = vcx.update(|window, cx| {
        page.update(cx, |p, cx| {
            p.bounds_for_range(3..3, gpui::Bounds::default(), window, cx)
        })
    });
    let bounds = bounds.expect("the caret has a box for the candidate window");
    assert!(f32::from(bounds.origin.x) > 10.0, "{bounds:?}");
}

#[test]
fn forms_emoji_and_cjk_at_selection_edges() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, "<input id=f>");
    vcx.simulate_click(point(px(5.0), px(10.0)), Modifiers::default());
    vcx.update(|window, cx| {
        page.update(cx, |p, cx| {
            p.replace_text_in_range(None, "a😀日b", window, cx);
        });
    });
    let text = vcx.update(|window, cx| {
        page.update(cx, |p, cx| {
            let mut actual = None;
            let all = p.text_length_utf16(window, cx);
            let emoji = p.text_for_range(1..3, &mut actual, window, cx);
            (all, emoji, actual)
        })
    });
    assert_eq!(text, (Some(5), Some("😀".to_owned()), Some(1..3)));
    // Selecting half of the surrogate pair selects nothing of it.
    vcx.update(|window, cx| page.update(cx, |p, cx| p.set_selected_text_range(1..2, window, cx)));
    let selected = vcx.update(|window, cx| {
        page.update(cx, |p, cx| {
            p.selected_text_range(false, window, cx).map(|s| s.range)
        })
    });
    assert_eq!(selected, Some(1..1));
    // Replace the CJK character, between the emoji and the b.
    vcx.update(|window, cx| {
        page.update(cx, |p, cx| {
            p.replace_text_in_range(Some(3..4), "語", window, cx);
        });
    });
    assert_eq!(value(&page, vcx, "f"), "a😀語b");
    vcx.simulate_keystrokes("left backspace");
    assert_eq!(
        value(&page, vcx, "f"),
        "a語b",
        "backspace removes the whole emoji"
    );
    vcx.simulate_keystrokes("right backspace");
    assert_eq!(value(&page, vcx, "f"), "ab", "and the whole CJK character");
}

#[test]
fn forms_clipboard_shortcuts_copy_cut_and_paste() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, "<input id=f value=copyme>");
    vcx.simulate_click(point(px(5.0), px(10.0)), Modifiers::default());
    let cmd = |k: &str| {
        format!(
            "{}-{k}",
            if cfg!(target_os = "macos") {
                "cmd"
            } else {
                "ctrl"
            }
        )
    };
    vcx.simulate_keystrokes(&cmd("a"));
    vcx.simulate_keystrokes(&cmd("x"));
    assert_eq!(value(&page, vcx, "f"), "");
    vcx.simulate_keystrokes(&cmd("v"));
    vcx.simulate_keystrokes(&cmd("v"));
    assert_eq!(value(&page, vcx, "f"), "copymecopyme");
}

#[test]
fn forms_enter_submits_an_input_and_breaks_a_line_in_a_textarea() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<form><input id=f></form><textarea id=t></textarea>",
    );
    let seen = record(&page, vcx);
    vcx.simulate_click(point(px(5.0), px(10.0)), Modifiers::default());
    vcx.simulate_input("x");
    vcx.simulate_keystrokes("enter");
    assert_eq!(count(&seen, &DomEventKind::Submit), 1);
    assert_eq!(
        count(&seen, &DomEventKind::Change),
        1,
        "enter commits the value"
    );
    vcx.simulate_click(point(px(5.0), px(40.0)), Modifiers::default());
    vcx.run_until_parked();
    vcx.simulate_input("a");
    vcx.simulate_keystrokes("enter");
    vcx.simulate_input("b");
    assert_eq!(value(&page, vcx, "t"), "a\nb");
    assert_eq!(
        count(&seen, &DomEventKind::Submit),
        1,
        "a text area does not submit"
    );
    // Leaving the text area with a new value fires change.
    vcx.simulate_click(point(px(5.0), px(10.0)), Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(count(&seen, &DomEventKind::Change), 2);
}
