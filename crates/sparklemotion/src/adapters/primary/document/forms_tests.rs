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

// The pages here carry no doctype, so they are quirks-mode pages, whose user-agent sheet
// gives a form a margin under it. The margin is reset with the others, so that where a field
// sits does not depend on the mode the page is in.
const CSS: &str = "html,body{margin:0}form{margin:0}\
    input,textarea{display:block;width:300px;height:30px;\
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
                    "input" => page.on_input("input, textarea, select", handler, cx),
                    "change" => page.on_change("input, textarea, select", handler, cx),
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
    assert_eq!(
        count(&seen, &DomEventKind::Submit { values: Vec::new() }),
        1
    );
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
        count(&seen, &DomEventKind::Submit { values: Vec::new() }),
        1,
        "a text area does not submit"
    );
    // Leaving the text area with a new value fires change.
    vcx.simulate_click(point(px(5.0), px(10.0)), Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(count(&seen, &DomEventKind::Change), 2);
}

fn node(
    page: &Entity<HtmlDocument>,
    vcx: &VisualTestContext,
    id: &str,
) -> crate::domain::ids::NodeId {
    vcx.read(|cx| {
        page.read(cx)
            .handle()
            .query_selector(cx, &format!("#{id}"))
            .expect("parses")
            .expect("found")
    })
}

fn checked(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, id: &str) -> bool {
    let n = node(page, vcx, id);
    vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| {
                doc.has_state(n, crate::domain::element_state::ElementState::Checked)
            })
            .expect("an element")
    })
}

#[test]
fn forms_check_boxes_and_radio_groups_toggle() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<style>input{display:block;width:20px;height:20px;margin:0;accent-color:rgb(255,0,0)}</style>\
         <input id=c type=checkbox><input id=r1 type=radio name=g checked><input id=r2 type=radio name=g>",
    );
    let seen = record(&page, vcx);
    vcx.simulate_click(point(px(10.0), px(10.0)), Modifiers::default());
    assert!(checked(&page, vcx, "c"));
    assert_eq!(count(&seen, &DomEventKind::Change), 1);
    vcx.run_until_parked();
    let red = crate::domain::color::Rgba::srgb8(255, 0, 0, 255);
    let painted = vcx.read(|cx| {
        page.read(cx).handle().frame(cx).is_some_and(|frame| {
            frame.flat.items().iter().any(|i| {
                matches!(i, crate::domain::item::DisplayItem::Fill(f)
                    if f.fill == crate::domain::fill::Fill::Solid(red))
            })
        })
    });
    assert!(painted, "a checked box is filled with accent-color");
    vcx.simulate_keystrokes("space");
    assert!(!checked(&page, vcx, "c"), "space toggles the focused box");
    vcx.simulate_click(point(px(10.0), px(75.0)), Modifiers::default());
    assert!(checked(&page, vcx, "r2"));
    assert!(!checked(&page, vcx, "r1"), "one radio per group");
}

#[test]
fn forms_a_range_follows_the_pointer() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<style>input{display:block;width:200px;height:20px;margin:0}</style>\
         <input id=r type=range min=0 max=100 step=5>",
    );
    vcx.simulate_click(point(px(225.0), px(10.0)), Modifiers::default());
    let r = node(&page, vcx, "r");
    let value = vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| doc.attribute(r, "value"))
            .expect("an element")
    });
    assert_eq!(value.as_deref(), Some("75"));
}

#[test]
fn forms_a_select_shows_its_label_and_chooses_from_its_menu() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<select id=s><option>Apple</option><option selected>Banana</option>\
         <option disabled>Cherry</option><option>Date</option></select>",
    );
    let seen = record(&page, vcx);
    vcx.run_until_parked();
    let s = node(&page, vcx, "s");
    let label = |vcx: &VisualTestContext| {
        vcx.read(|cx| {
            page.read(cx)
                .handle()
                .read(cx, |doc| doc.attribute(s, "data-sparklemotion-label"))
                .expect("an element")
        })
    };
    assert_eq!(label(vcx).as_deref(), Some("Banana"));
    vcx.simulate_click(point(px(10.0), px(8.0)), Modifiers::default());
    let options = vcx.read(|cx| {
        page.read(cx).model.read(cx).menu().map(|m| {
            m.options
                .iter()
                .map(|o| (o.label.clone(), o.disabled))
                .collect::<Vec<_>>()
        })
    });
    assert_eq!(
        options,
        Some(vec![
            ("Apple".to_owned(), false),
            ("Banana".to_owned(), false),
            ("Cherry".to_owned(), true),
            ("Date".to_owned(), false),
        ])
    );
    let deliveries = vcx.update(|_, cx| {
        let model = page.read(cx).model.clone();
        model.update(cx, |model, cx| model.choose(2, cx))
    });
    assert!(deliveries.is_empty(), "a disabled option is not chosen");
    vcx.simulate_click(point(px(10.0), px(8.0)), Modifiers::default());
    vcx.update(|window, cx| {
        let model = page.read(cx).model.clone();
        let deliveries = model.update(cx, |model, cx| model.choose(3, cx));
        super::events::deliver(deliveries, window, cx);
    });
    vcx.run_until_parked();
    assert_eq!(label(vcx).as_deref(), Some("Date"));
    assert_eq!(count(&seen, &DomEventKind::Change), 1);
    let open = vcx.read(|cx| page.read(cx).model.read(cx).menu().is_some());
    assert!(!open, "choosing closes the menu");
}

fn matches(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, id: &str, selector: &str) -> bool {
    let n = node(page, vcx, id);
    vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| doc.matches(n, selector))
            .expect("a valid selector")
    })
}

#[test]
fn forms_user_invalid_waits_for_the_user_and_user_valid_follows_a_value() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<style>input { display: block } input:user-invalid { color: rgb(255,0,0) }</style>\
         <input id=a required><input id=b placeholder=' '>",
    );
    vcx.run_until_parked();
    assert!(
        matches(&page, vcx, "a", "[data-sparklemotion-invalid]"),
        ":invalid matches at once"
    );
    assert!(
        !matches(&page, vcx, "a", "[data-sparklemotion-user-invalid]"),
        "but not :user-invalid"
    );
    assert!(
        matches(&page, vcx, "b", "[data-sparklemotion-placeholder-shown]"),
        "a one-space placeholder shows"
    );
    // Type into #a, clear it and leave: now it is user-invalid.
    vcx.simulate_click(point(px(5.0), px(10.0)), Modifiers::default());
    vcx.simulate_input("x");
    vcx.simulate_keystrokes("backspace");
    vcx.simulate_click(point(px(5.0), px(40.0)), Modifiers::default());
    vcx.run_until_parked();
    assert!(
        !matches(&page, vcx, "a", "[data-sparklemotion-user-invalid]"),
        "an unchanged value is not judged"
    );
    vcx.simulate_click(point(px(5.0), px(10.0)), Modifiers::default());
    vcx.simulate_input("y");
    vcx.simulate_click(point(px(5.0), px(40.0)), Modifiers::default());
    vcx.run_until_parked();
    assert!(
        matches(&page, vcx, "a", "[data-sparklemotion-user-valid]"),
        "a value the user left is user-valid"
    );
    assert!(matches(&page, vcx, "a", "[data-sparklemotion-valid]"));
    vcx.simulate_click(point(px(5.0), px(10.0)), Modifiers::default());
    vcx.simulate_keystrokes("backspace");
    vcx.simulate_click(point(px(5.0), px(40.0)), Modifiers::default());
    vcx.run_until_parked();
    assert!(matches(
        &page,
        vcx,
        "a",
        "[data-sparklemotion-user-invalid]"
    ));
    let a = node(&page, vcx, "a");
    let color = vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| doc.computed_style(a, "color"))
            .expect("a style")
    });
    assert_eq!(
        color, "rgb(255, 0, 0)",
        "the shim's rewritten :user-invalid rule applies"
    );
    assert!(
        !matches(&page, vcx, "b", "[data-sparklemotion-placeholder-shown]")
            || value(&page, vcx, "b").is_empty()
    );
}

#[test]
fn forms_submit_carries_named_values_and_an_invalid_form_does_not_submit() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<form id=f><input id=t name=q value=rust inputmode=search autocomplete=off>\
         <input type=checkbox name=c value=yes checked><input type=checkbox name=d>\
         <input type=radio name=r value=one><input type=radio name=r value=two checked>\
         <input type=hidden name=h value=secret><select name=s><option value=1>One</option>\
         <option value=2 selected>Two</option></select><input name=off disabled value=x>\
         <input id=e type=email name=e><button id=go name=go value=now>Go</button></form>",
    );
    let seen = record(&page, vcx);
    let go = node(&page, vcx, "go");
    let submit = |vcx: &mut VisualTestContext| {
        vcx.update(|window, cx| {
            let model = page.read(cx).model.clone();
            let deliveries = model.update(cx, |model, cx| model.activate_node(go, cx));
            super::events::deliver(deliveries, window, cx);
        });
        vcx.run_until_parked();
    };
    submit(vcx);
    let values = seen.borrow().iter().find_map(|e| match &e.kind {
        DomEventKind::Submit { values } => Some(values.clone()),
        _ => None,
    });
    let pairs = |list: &[(&str, &str)]| {
        list.iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        values,
        Some(pairs(&[
            ("q", "rust"),
            ("c", "yes"),
            ("r", "two"),
            ("h", "secret"),
            ("s", "2"),
            ("e", ""),
            ("go", "now"),
        ]))
    );
    let t = node(&page, vcx, "t");
    let hints = vcx.read(|cx| {
        page.read(cx).handle().read(cx, |doc| {
            (
                doc.attribute(t, "inputmode"),
                doc.attribute(t, "autocomplete"),
            )
        })
    });
    assert_eq!(
        hints,
        (Ok(Some("search".to_owned())), Ok(Some("off".to_owned())))
    );
    // An address that is not one blocks the next submission.
    let e = node(&page, vcx, "e");
    vcx.update(|_, cx| {
        page.read(cx).handle().update(cx, |doc| {
            doc.edit_text(
                e,
                crate::adapters::secondary::engine::TextEdit::Insert("nope".into()),
            )
        })
    })
    .expect("edits");
    seen.borrow_mut().clear();
    submit(vcx);
    assert_eq!(
        count(&seen, &DomEventKind::Submit { values: Vec::new() }),
        0,
        "blocked"
    );
    assert!(
        matches(&page, vcx, "e", "[data-sparklemotion-user-invalid]"),
        "submitting judges every control"
    );
}

#[test]
fn forms_field_sizing_content_grows_a_textarea_within_its_limits() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        // The app stylesheet's `font` shorthand resets `line-height`, so the rule needs an id
        // to outrank it.
        "<style>textarea#t{field-sizing:content;height:auto;min-height:2lh;max-height:4lh;\
         line-height:20px;box-sizing:content-box}</style><textarea id=t></textarea>",
    );
    vcx.run_until_parked();
    let t = node(&page, vcx, "t");
    let height = |vcx: &VisualTestContext| {
        vcx.read(|cx| {
            page.read(cx)
                .handle()
                .read(cx, |doc| doc.rect_of(t).map(|r| r.size.height.0))
                .expect("a box")
        })
    };
    assert_eq!(height(vcx), 40.0, "an empty field is min-height, 2lh");
    vcx.simulate_click(point(px(5.0), px(10.0)), Modifiers::default());
    vcx.simulate_input("a");
    for _ in 0..2 {
        vcx.simulate_keystrokes("enter");
        vcx.simulate_input("b");
    }
    vcx.run_until_parked();
    assert_eq!(height(vcx), 60.0, "three lines");
    for _ in 0..4 {
        vcx.simulate_keystrokes("enter");
        vcx.simulate_input("c");
    }
    vcx.run_until_parked();
    assert_eq!(height(vcx), 80.0, "capped at max-height, 4lh");
}

#[test]
fn forms_a_password_field_shows_bullets_copies_nothing_and_submits_its_value() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<form id=f><input id=p type=password name=pw></form>",
    );
    let seen = record(&page, vcx);
    vcx.simulate_click(point(px(5.0), px(10.0)), Modifiers::default());
    vcx.simulate_input("pa日🙂");
    assert_eq!(
        value(&page, vcx, "p"),
        "\u{2022}".repeat(4),
        "one bullet per character"
    );
    vcx.simulate_keystrokes("backspace");
    vcx.write_to_clipboard(gpui::ClipboardItem::new_string("before".to_owned()));
    vcx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a cmd-c"
    } else {
        "ctrl-a ctrl-c"
    });
    let copied = vcx.read(|cx| cx.read_from_clipboard().and_then(|c| c.text()));
    assert_eq!(
        copied.as_deref(),
        Some("before"),
        "a password is not copied"
    );
    vcx.simulate_keystrokes("right enter");
    vcx.run_until_parked();
    let values = seen.borrow().iter().find_map(|e| match &e.kind {
        DomEventKind::Submit { values } => Some(values.clone()),
        _ => None,
    });
    assert_eq!(values, Some(vec![("pw".to_owned(), "pa日".to_owned())]));
}

#[test]
fn forms_datalist_suggestions_follow_typing_and_fill_the_field() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<input id=i list=langs><datalist id=langs><option value=Rust>\
         <option value=Ruby><option value=Go><option disabled value=Rexx></datalist>",
    );
    let seen = record(&page, vcx);
    let suggested = |vcx: &VisualTestContext| {
        vcx.read(|cx| {
            page.read(cx).model.read(cx).menu().map(|m| {
                m.options
                    .iter()
                    .map(|o| o.value.clone())
                    .collect::<Vec<_>>()
            })
        })
    };
    vcx.simulate_click(point(px(5.0), px(10.0)), Modifiers::default());
    assert_eq!(
        suggested(vcx),
        Some(vec!["Rust".to_owned(), "Ruby".to_owned(), "Go".to_owned()]),
        "an empty field offers every enabled option"
    );
    vcx.simulate_input("RU");
    assert_eq!(
        suggested(vcx),
        Some(vec!["Rust".to_owned(), "Ruby".to_owned()])
    );
    vcx.simulate_input("x");
    assert_eq!(suggested(vcx), None, "nothing matches, so the menu closes");
    vcx.simulate_keystrokes("backspace");
    vcx.update(|window, cx| {
        let model = page.read(cx).model.clone();
        let deliveries = model.update(cx, |model, cx| model.choose(1, cx));
        super::events::deliver(deliveries, window, cx);
    });
    vcx.run_until_parked();
    assert_eq!(value(&page, vcx, "i"), "Ruby");
    assert_eq!(suggested(vcx), None, "choosing closes the menu");
    assert_eq!(
        count(&seen, &DomEventKind::Input),
        5,
        "three typed, one deleted, one chosen"
    );
}

#[test]
fn forms_up_and_down_step_a_number_field_within_its_range() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<input id=n type=number min=0 max=1 step=0.25 value=0.5>",
    );
    let seen = record(&page, vcx);
    vcx.simulate_click(point(px(5.0), px(10.0)), Modifiers::default());
    vcx.simulate_keystrokes("up");
    assert_eq!(value(&page, vcx, "n"), "0.75");
    vcx.simulate_keystrokes("up up");
    assert_eq!(value(&page, vcx, "n"), "1", "held to max");
    vcx.simulate_keystrokes("down");
    assert_eq!(value(&page, vcx, "n"), "0.75");
    assert_eq!(
        count(&seen, &DomEventKind::Input),
        3,
        "no input when max holds the value"
    );
}

#[test]
fn forms_the_keyboard_works_a_select_menu() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<select id=s><option>Apple</option><option disabled>Banana</option>\
         <option>Cherry</option></select>",
    );
    vcx.run_until_parked();
    let s = node(&page, vcx, "s");
    let label = |vcx: &VisualTestContext| {
        vcx.read(|cx| {
            page.read(cx)
                .handle()
                .read(cx, |doc| doc.attribute(s, "data-sparklemotion-label"))
                .expect("an element")
        })
    };
    let open_menu =
        |vcx: &VisualTestContext| vcx.read(|cx| page.read(cx).model.read(cx).menu().is_some());
    vcx.simulate_click(point(px(10.0), px(8.0)), Modifiers::default());
    vcx.simulate_keystrokes("escape");
    assert!(!open_menu(vcx), "escape closes");
    vcx.simulate_click(point(px(10.0), px(8.0)), Modifiers::default());
    vcx.simulate_keystrokes("down enter");
    vcx.run_until_parked();
    assert!(!open_menu(vcx));
    assert_eq!(
        label(vcx).as_deref(),
        Some("Cherry"),
        "down skips the disabled option"
    );
}

#[test]
fn forms_the_keyboard_picks_a_suggestion_and_enter_without_one_submits() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(
        &mut cx,
        "<form><input id=i name=q list=l></form>\
         <datalist id=l><option value=Rust><option value=Ruby></datalist>",
    );
    let seen = record(&page, vcx);
    vcx.simulate_click(point(px(5.0), px(10.0)), Modifiers::default());
    vcx.simulate_input("r");
    vcx.simulate_keystrokes("down down enter");
    vcx.run_until_parked();
    assert_eq!(value(&page, vcx, "i"), "Ruby");
    assert_eq!(
        count(&seen, &DomEventKind::Submit { values: Vec::new() }),
        0
    );
    vcx.simulate_keystrokes("backspace");
    assert!(
        vcx.read(|cx| page.read(cx).model.read(cx).menu().is_some()),
        "Rub offers Ruby"
    );
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert_eq!(value(&page, vcx, "i"), "Rub", "no option was moved to");
    assert_eq!(
        count(&seen, &DomEventKind::Submit { values: Vec::new() }),
        1
    );
}

#[test]
fn forms_a_long_menu_scrolls_to_the_option_the_keys_move_to() {
    let mut cx = TestAppContext::single();
    let options: String = (0..60)
        .map(|i| format!("<option>Item {i}</option>"))
        .collect::<Vec<_>>()
        .concat();
    let (page, vcx) = open(&mut cx, &format!("<select id=s>{options}</select>"));
    vcx.run_until_parked();
    // Whether option `index` lies inside the menu's visible box.
    let shown = |vcx: &VisualTestContext, index: usize| {
        vcx.read(|cx| {
            let scroll = page.read(cx).model.read(cx).menu_scroll().clone();
            let item = scroll.bounds_for_item(index).expect("a laid-out option");
            let view = scroll.bounds();
            let offset = scroll.offset().y;
            item.top() + offset >= view.top() && item.bottom() + offset <= view.bottom()
        })
    };
    vcx.simulate_click(point(px(10.0), px(8.0)), Modifiers::default());
    vcx.run_until_parked();
    assert!(shown(vcx, 0));
    assert!(!shown(vcx, 45), "the menu is shorter than its options");
    for _ in 0..45 {
        vcx.simulate_keystrokes("down");
    }
    vcx.run_until_parked();
    assert!(
        shown(vcx, 45),
        "moving down scrolls the active option into view"
    );
    assert!(!shown(vcx, 0));
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    vcx.simulate_click(point(px(10.0), px(8.0)), Modifiers::default());
    vcx.run_until_parked();
    assert!(
        shown(vcx, 45),
        "a menu opens with its selected option in view"
    );
}
