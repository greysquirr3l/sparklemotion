//! Window integration in GPUI's test platform: the shared theme.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    TestAppContext, VisualTestContext, Window, div, px,
};

use super::HtmlDocument;
use crate::adapters::primary::theme::{color, set_theme, theme};
use crate::domain::fill::Fill;
use crate::domain::item::DisplayItem;
use crate::domain::theme::Theme;

/// A native panel painted with the theme's surface, beside a document that uses it too.
struct Shell {
    page: Entity<HtmlDocument>,
    /// The surface colour the native panel was last rendered with.
    native: Rc<Cell<Option<gpui::Rgba>>>,
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let surface = color(theme(cx).surface);
        self.native.set(Some(surface));
        div()
            .size_full()
            .child(div().h(px(40.0)).bg(surface))
            .child(div().h(px(200.0)).child(self.page.clone()))
    }
}

/// The colour the document painted its background with, as 8-bit sRGB. The body's background
/// goes to the canvas, so it is the first fill of the frame.
fn document_surface(page: &Entity<HtmlDocument>, vcx: &VisualTestContext) -> Option<[u8; 4]> {
    vcx.read(|cx| {
        let frame = page.read(cx).handle().frame(cx)?;
        frame.flat.items().iter().find_map(|item| match item {
            DisplayItem::Fill(fill) => match &fill.fill {
                Fill::Solid(colour) => Some(colour.to_srgb8()),
                _ => None,
            },
            _ => None,
        })
    })
}

fn presents(page: &Entity<HtmlDocument>, vcx: &VisualTestContext) -> u64 {
    vcx.read(|cx| page.read(cx).stats(cx).present.builds)
}

#[test]
fn window_a_theme_switch_reaches_native_views_and_documents_in_one_frame() {
    let mut cx = TestAppContext::single();
    cx.update(|cx| set_theme(Theme::light(), cx));
    let native = Rc::new(Cell::new(None));
    let (shell, vcx) = cx.add_window_view({
        let native = Rc::clone(&native);
        move |_, cx| {
            let page = HtmlDocument::new(
                "<body></body>",
                "html,body{margin:0;height:100%}body{background:var(--theme-surface)}",
                cx,
            )
            .expect("parses");
            Shell {
                page: cx.new(|_| page),
                native,
            }
        }
    });
    vcx.run_until_parked();
    let page = vcx.read(|cx| shell.read(cx).page.clone());
    let light = Theme::light().surface;
    assert_eq!(native.get(), Some(color(light)));
    assert_eq!(document_surface(&page, vcx), Some(light.to_srgb8()));

    let before = presents(&page, vcx);
    vcx.update(|_, cx| set_theme(Theme::dark(), cx));
    vcx.run_until_parked();
    let dark = Theme::dark().surface;
    assert_eq!(native.get(), Some(color(dark)), "the native panel");
    assert_eq!(
        document_surface(&page, vcx),
        Some(dark.to_srgb8()),
        "the document"
    );
    assert_eq!(
        presents(&page, vcx),
        before + 1,
        "one frame built the switch"
    );
}

#[test]
fn window_a_theme_applied_again_writes_nothing() {
    let mut cx = TestAppContext::single();
    let (page, vcx) =
        cx.add_window_view(|_, cx| HtmlDocument::new("<p>x</p>", "", cx).expect("parses"));
    vcx.run_until_parked();
    let resolves = vcx.read(|cx| page.read(cx).stats(cx).present.resolves);
    vcx.update(|_, cx| {
        page.update(cx, |page, cx| {
            page.apply_theme(&Theme::dark(), cx).expect("applies");
            page.apply_theme(&Theme::dark(), cx).expect("applies");
        });
    });
    vcx.run_until_parked();
    let after = vcx.read(|cx| page.read(cx).stats(cx).present.resolves);
    assert_eq!(after, resolves + 1, "one edit, one resolve");
    let value = vcx.read(|cx| {
        let handle = page.read(cx).handle();
        handle.read(cx, |doc| {
            let root = doc.root().expect("root");
            doc.computed_style(root, "--theme-canvas")
        })
    });
    assert_eq!(value.expect("set").trim(), "rgb(21 20 27 / 1)");
}

/// The family of the font the document's first text run uses.
fn first_run_family(html: &str) -> Option<String> {
    use crate::adapters::secondary::engine::{EngineDocument, EngineOptions};
    let mut doc = EngineDocument::from_html(html, EngineOptions::default()).ok()?;
    doc.resolve(0.0).ok()?;
    let build = doc.build_display_list().ok()?;
    let font = build.list.items().iter().find_map(|item| match item {
        DisplayItem::GlyphRun(run) => Some(run.font),
        _ => None,
    })?;
    build.resources.font(font)?.family_name.clone()
}

#[test]
fn window_bundled_fonts_reach_documents_made_after_them() {
    const FAMILY: &str = "Ohmy Window Bundled";
    let page = format!("<p style='font-family:\"{FAMILY}\"'>bundled</p>");
    assert_ne!(first_run_family(&page).as_deref(), Some(FAMILY));
    let cx = TestAppContext::single();
    let font = crate::adapters::secondary::test_font::ttf_boxes(FAMILY);
    cx.update(|cx| crate::adapters::primary::theme::register_fonts(vec![font], cx))
        .expect("registers");
    assert_eq!(first_run_family(&page).as_deref(), Some(FAMILY));
}
