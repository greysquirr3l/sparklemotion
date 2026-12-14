//! Documents written with `html_document!`, in a window of GPUI's test platform.

use gpui::{
    AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render,
    Styled as _, TestAppContext, VisualTestContext, Window, div, point, px, rgb,
};

use super::{DocumentTemplate, HtmlDocument, Sizing};
use crate::application::patch_template::PatchStats;
use crate::domain::ids::NodeId;
use crate::domain::item::DisplayItem;
use crate::html_document;

struct Shell {
    page: Entity<HtmlDocument>,
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div().size_full().child(self.page.clone())
    }
}

fn open(
    cx: &mut TestAppContext,
    make: impl FnOnce(&mut gpui::App) -> Entity<HtmlDocument> + 'static,
) -> (Entity<HtmlDocument>, &mut VisualTestContext) {
    let (shell, vcx) = cx.add_window_view(move |_, cx| Shell { page: make(cx) });
    vcx.run_until_parked();
    let page = vcx.read(|cx| shell.read(cx).page.clone());
    (page, vcx)
}

fn select(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, selector: &str) -> NodeId {
    vcx.read(|cx| {
        page.read(cx)
            .handle()
            .query_selector(cx, selector)
            .expect("parses")
            .expect("found")
    })
}

fn text(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, selector: &str) -> String {
    let node = select(page, vcx, selector);
    vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| doc.text_content(node))
            .expect("an element")
    })
}

/// A small but real page: a stylesheet, a header with navigation, a card with a bound count
/// and class, a list, and a form.
fn inbox(name: &str, unread: u32, items: &[&str]) -> DocumentTemplate {
    let tone = if unread > 0 { "card busy" } else { "card" };
    let items: Vec<String> = items.iter().map(|s| (*s).to_owned()).collect();
    html_document! {
        <style>"
            html, body { margin: 0; font: 14px/1.4 sans-serif }
            header { display: flex; gap: 12px; padding: 8px 16px; background: #222; color: white }
            nav a { color: inherit; text-decoration: none }
            .card { margin: 16px; padding: 12px; width: 300px; border-radius: 8px;
                    background: rgb(240, 240, 240) }
            .card.busy { background: rgb(0, 128, 128); color: white }
            ul { margin: 0 16px; padding-left: 20px }
        "</style>
        <header>
            <h1 style="font-size: 18px; margin: 0">"Hello, " {name}</h1>
            <nav><a href="#inbox">"Inbox"</a> <a href="#sent">"Sent"</a></nav>
        </header>
        <main>
            <section class={tone} data-count={unread}>
                <p id="count">{unread} " unread"</p>
                {if unread == 0 { <p class="empty">"All caught up"</p> } else {}}
            </section>
            <ul id="items">
                {for item in items { <li>{item}</li> }}
            </ul>
            <form>
                <label>"Reply" <input type="text" name="reply" placeholder="Write a reply"></label>
                <button type="submit">"Send"</button>
            </form>
        </main>
    }
}

#[test]
fn html_document_a_realistic_page_renders_from_its_template() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, |cx| {
        let page = HtmlDocument::from_template(inbox("Ada", 2, &["Lunch?", "Invoice"]), cx)
            .expect("the template mounts");
        cx.new(|_| page.sizing(Sizing::Fill))
    });
    assert_eq!(text(&page, vcx, "h1"), "Hello, Ada");
    assert_eq!(text(&page, vcx, "#count"), "2 unread");
    assert_eq!(text(&page, vcx, "#items"), "Lunch?Invoice");
    let card = select(&page, vcx, "section.card.busy");
    let (rect, painted) = vcx.read(|cx| {
        let handle = page.read(cx).handle();
        let rect = handle.read(cx, |doc| doc.rect_of(card)).expect("laid out");
        let frame = handle.frame(cx).expect("painted");
        let painted = frame
            .flat
            .items()
            .iter()
            .any(|i| matches!(i, DisplayItem::Fill(f) if f.node == card));
        (rect, painted)
    });
    assert!((rect.size.width.0 - 324.0).abs() < 0.5, "{rect:?}");
    assert!(painted, "the card's background is in the display list");
    let input = select(&page, vcx, "input[name=reply]");
    let placeholder = vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| doc.attribute(input, "placeholder"))
            .expect("an element")
    });
    assert_eq!(placeholder.as_deref(), Some("Write a reply"));
}

#[test]
fn html_document_changing_a_bound_value_patches_only_the_affected_node() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, |cx| {
        let page = HtmlDocument::from_template(inbox("Ada", 2, &["Lunch?"]), cx)
            .expect("the template mounts");
        cx.new(|_| page)
    });
    let selectors = ["h1", "section", "#count", "#items", "li", "form", "input"];
    let before = selectors.map(|s| select(&page, vcx, s));
    let resolves = vcx.read(|cx| page.read(cx).stats(cx).present.resolves);

    let stats = vcx
        .update(|_, cx| page.update(cx, |page, cx| page.patch(inbox("Ada", 3, &["Lunch?"]), cx)));
    // The count's text and the card's `data-count`: nothing else is written.
    assert_eq!(
        stats.expect("patches"),
        PatchStats {
            texts: 1,
            attributes: 1,
            ..PatchStats::default()
        }
    );
    vcx.run_until_parked();
    assert_eq!(text(&page, vcx, "#count"), "3 unread");
    assert_eq!(
        selectors.map(|s| select(&page, vcx, s)),
        before,
        "no node replaced"
    );
    let after = vcx.read(|cx| page.read(cx).stats(cx).present.resolves);
    assert_eq!(after, resolves + 1, "one new frame for the patch");

    let same = vcx
        .update(|_, cx| page.update(cx, |page, cx| page.patch(inbox("Ada", 3, &["Lunch?"]), cx)));
    assert!(
        same.expect("patches").is_empty(),
        "the same values write nothing"
    );
}

#[test]
fn html_document_branches_and_lists_patch_in_place() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, |cx| {
        let page =
            HtmlDocument::from_template(inbox("Ada", 1, &["a"]), cx).expect("the template mounts");
        cx.new(|_| page)
    });
    let form = select(&page, vcx, "form");
    let stats = vcx
        .update(|_, cx| {
            page.update(cx, |page, cx| {
                page.patch(inbox("Ada", 0, &["a", "b", "c"]), cx)
            })
        })
        .expect("patches");
    // The card's class and data-count, its count text, the new paragraph and its text, and two
    // list items with their text.
    assert_eq!(stats.attributes, 2);
    assert_eq!(stats.inserted, 2 + 4);
    vcx.run_until_parked();
    assert_eq!(text(&page, vcx, ".empty"), "All caught up");
    assert_eq!(text(&page, vcx, "#items"), "abc");
    assert_eq!(select(&page, vcx, "form"), form);

    vcx.update(|_, cx| page.update(cx, |page, cx| page.patch(inbox("Ada", 5, &[]), cx)))
        .expect("patches");
    vcx.run_until_parked();
    assert_eq!(text(&page, vcx, "#items"), "");
    let gone = vcx.read(|cx| {
        page.read(cx)
            .handle()
            .query_selector(cx, ".empty")
            .expect("parses")
    });
    assert_eq!(gone, None);
}

struct Counter {
    count: u32,
}

#[test]
fn html_document_a_bound_document_follows_its_state_through_handlers() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, |cx| {
        let state = cx.new(|_| Counter { count: 0 });
        HtmlDocument::bind(
            &state,
            |counter, binder| {
                let add = binder.listener(|counter, _, _, cx| {
                    counter.count += 1;
                    cx.notify();
                });
                html_document! {
                    <style>"html, body { margin: 0 } button { display: block; width: 200px; height: 40px }"</style>
                    <button id="add" on:click={add}>"Clicked " {counter.count} " times"</button>
                    {if counter.count > 1 { <p id="thanks">"Thanks!"</p> } else {}}
                }
            },
            cx,
        )
        .expect("the template mounts")
    });
    let button = select(&page, vcx, "#add");
    assert_eq!(text(&page, vcx, "#add"), "Clicked 0 times");
    for _ in 0..2 {
        vcx.simulate_click(point(px(20.0), px(20.0)), Modifiers::default());
        vcx.run_until_parked();
    }
    assert_eq!(text(&page, vcx, "#add"), "Clicked 2 times");
    assert_eq!(text(&page, vcx, "#thanks"), "Thanks!");
    assert_eq!(
        select(&page, vcx, "#add"),
        button,
        "the button was patched, not rebuilt"
    );
}

struct Task {
    id: u32,
    title: &'static str,
}

fn tasks(order: &[u32]) -> DocumentTemplate {
    let all = [
        Task {
            id: 1,
            title: "Write",
        },
        Task {
            id: 2,
            title: "Review",
        },
        Task {
            id: 3,
            title: "Ship",
        },
    ];
    let shown: Vec<&Task> = order
        .iter()
        .filter_map(|id| all.iter().find(|t| t.id == *id))
        .collect();
    html_document! {
        <ol id="tasks">
            {for task in shown { <li key={task.id} id={format!("t{}", task.id)}>{task.title}</li> }}
        </ol>
        <p id="after">"end"</p>
    }
}

#[test]
fn html_document_a_keyed_list_moves_its_items_when_reordered() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, |cx| {
        let page = HtmlDocument::from_template(tasks(&[1, 2, 3]), cx).expect("mounts");
        cx.new(|_| page)
    });
    let before = ["#t1", "#t2", "#t3"].map(|s| select(&page, vcx, s));
    let stats = vcx
        .update(|_, cx| page.update(cx, |page, cx| page.patch(tasks(&[3, 1, 2]), cx)))
        .expect("patches");
    assert_eq!(
        stats,
        PatchStats {
            moved: 1,
            ..PatchStats::default()
        }
    );
    vcx.run_until_parked();
    assert_eq!(text(&page, vcx, "#tasks"), "ShipWriteReview");
    assert_eq!(["#t1", "#t2", "#t3"].map(|s| select(&page, vcx, s)), before);

    // Dropping the first item removes it alone; the others keep their nodes.
    let stats = vcx
        .update(|_, cx| page.update(cx, |page, cx| page.patch(tasks(&[1, 2]), cx)))
        .expect("patches");
    assert_eq!(
        stats,
        PatchStats {
            removed: 1,
            ..PatchStats::default()
        }
    );
    vcx.run_until_parked();
    assert_eq!(text(&page, vcx, "#tasks"), "WriteReview");
    assert_eq!(select(&page, vcx, "#t2"), before[1]);
}

#[test]
fn html_document_an_inline_svg_icon_draws_and_follows_its_colour() {
    let mut cx = TestAppContext::single();
    let icon = |colour: &'static str| {
        html_document! {
            <button id="save" style={format!("color: {colour}")}>
                <svg id="icon" width="16" height="16" viewbox="0 0 16 16">
                    <lineargradient id="g"><stop offset="0" stop-color="currentColor"></stop></lineargradient>
                    <rect width="16" height="16" fill="currentColor"></rect>
                </svg>
                "Save"
            </button>
        }
    };
    let (page, vcx) = open(&mut cx, move |cx| {
        let page = HtmlDocument::from_template(icon("rgb(255, 0, 0)"), cx).expect("mounts");
        cx.new(|_| page)
    });
    let svg = select(&page, vcx, "#icon");
    let painted = |vcx: &VisualTestContext| {
        vcx.read(|cx| {
            let handle = page.read(cx).handle();
            let rect = handle.read(cx, |doc| doc.rect_of(svg)).expect("laid out");
            let frame = handle.frame(cx).expect("painted");
            let image = frame.flat.items().iter().find_map(|i| match i {
                DisplayItem::Image(image) if image.node == svg => Some(image.resource),
                _ => None,
            });
            let pixel = image.and_then(|id| match frame.resources.image(id) {
                Some(crate::domain::resources::ImageData::Rgba8 {
                    pixels,
                    width: _,
                    height: _,
                }) => pixels.get(..4).map(<[u8]>::to_vec),
                _ => None,
            });
            (rect.size.width.0, rect.size.height.0, pixel)
        })
    };
    let (width, height, pixel) = painted(vcx);
    assert_eq!((width, height), (16.0, 16.0));
    assert_eq!(pixel.as_deref(), Some([255, 0, 0, 255].as_slice()));
    vcx.update(|_, cx| page.update(cx, |page, cx| page.patch(icon("rgb(0, 0, 255)"), cx)))
        .expect("patches");
    vcx.run_until_parked();
    let (_, _, pixel) = painted(vcx);
    assert_eq!(
        pixel.as_deref(),
        Some([0, 0, 255, 255].as_slice()),
        "the icon follows `color`"
    );
}

/// A native view that fills itself with one colour.
struct Solid(u32);

impl Render for Solid {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div().size_full().bg(rgb(self.0))
    }
}

#[test]
fn html_document_a_native_view_in_a_slot_paints_where_css_puts_it() {
    let mut cx = TestAppContext::single();
    let (page, vcx) = open(&mut cx, |cx| {
        let editor = cx.new(|_| Solid(0x00_ff_00));
        let page = HtmlDocument::from_template(
            html_document! {
                <style>"html, body { margin: 0 } gpui-view { display: block; width: 120px; height: 40px }"</style>
                <nav>"Files"</nav>
                <@{editor} />
            },
            cx,
        )
        .expect("the template mounts");
        cx.new(|_| page)
    });
    vcx.run_until_parked();
    // The macro names the slot after the view's entity, so the document holds one slot element.
    let slot = select(&page, vcx, "gpui-view");
    let rect = vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| doc.rect_of(slot))
            .expect("laid out")
    });
    assert_eq!((rect.size.width.0, rect.size.height.0), (120.0, 40.0));
    let painted = vcx.read(|cx| {
        page.read(cx)
            .handle()
            .frame(cx)
            .expect("painted")
            .flat
            .items()
            .iter()
            .any(|i| matches!(i, DisplayItem::Slot(item) if item.node == slot))
    });
    assert!(painted, "the view's slot is in the display list");
}
