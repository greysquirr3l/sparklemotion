//! The document view in a headless window, beside native GPUI elements.
//!
//! These use GPUI's `HeadlessAppContext` with CoreText and the headless Metal renderer, so they
//! read real pixels; both exist on macOS only.
#![cfg(any(target_os = "macos", target_os = "linux"))]
#![expect(
    clippy::literal_string_with_formatting_args,
    reason = "CSS braces in test pages look like format arguments"
)]

use std::sync::Arc;

use gpui::{
    AnyWindowHandle, AppContext as _, Context, Entity, HeadlessAppContext, IntoElement,
    ParentElement as _, Render, Styled as _, Window, WindowHandle, div, px, rgb, size, white,
};
use image::RgbaImage;

use super::{DocumentEvent, DocumentStats, HtmlDocument, Sizing};
use crate::domain::geometry::{Point, Px};

/// A column: a native red bar 40 px tall, then the document, then a native green bar, in a box
/// whose width the test controls.
struct Shell {
    page: Entity<HtmlDocument>,
    width: f32,
    sizing: Sizing,
    events: Vec<DocumentEvent>,
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        let page = match self.sizing {
            Sizing::Fill => div().min_h_0().flex_1().child(self.page.clone()),
            Sizing::ContentHeight => div().child(self.page.clone()),
        };
        div().size_full().bg(white()).child(
            div()
                .flex()
                .flex_col()
                .w(px(self.width))
                .h_full()
                .child(div().h(px(40.0)).bg(rgb(0xff_00_00)))
                .child(page)
                .child(div().h(px(30.0)).bg(rgb(0x00_ff_00))),
        )
    }
}

struct Harness {
    cx: HeadlessAppContext,
    window: WindowHandle<Shell>,
    page: Entity<HtmlDocument>,
}

const BODY: &str = "html,body{margin:0}";

impl Harness {
    fn new(html: &str, css: &str, sizing: Sizing) -> Self {
        let text = text_system();
        let mut cx = HeadlessAppContext::with_platform(
            text,
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        let (html, css) = (html.to_owned(), format!("{BODY}{css}"));
        let window = cx
            .open_window(size(px(200.0), px(200.0)), move |_, cx| {
                let page = HtmlDocument::new(&html, &css, cx).expect("parses");
                let page = cx.new(|_| page.sizing(sizing));
                cx.new(|cx| {
                    cx.subscribe(&page, |shell: &mut Shell, _, event: &DocumentEvent, _| {
                        shell.events.push(event.clone());
                    })
                    .detach();
                    Shell {
                        page,
                        width: 200.0,
                        sizing,
                        events: Vec::new(),
                    }
                })
            })
            .expect("window opens");
        let page = cx
            .update_window(window.into(), |view, _, cx| {
                view.downcast::<Shell>()
                    .expect("shell")
                    .read(cx)
                    .page
                    .clone()
            })
            .expect("window alive");
        Self { cx, window, page }
    }

    fn any(&self) -> AnyWindowHandle {
        self.window.into()
    }

    fn frame(&mut self) -> DocumentStats {
        let handle = self.any();
        self.cx
            .update_window(handle, |_, window, _| window.refresh())
            .expect("window alive");
        self.cx.run_until_parked();
        let page = self.page.clone();
        self.cx.update(|cx| page.read(cx).stats(cx))
    }

    fn shot(&mut self) -> RgbaImage {
        self.frame();
        self.cx.capture_screenshot(self.any()).expect("renderer")
    }

    fn set_width(&mut self, width: f32) {
        let handle = self.any();
        self.cx
            .update_window(handle, |view, _, cx| {
                let shell = view.downcast::<Shell>().expect("shell");
                shell.update(cx, |shell, cx| {
                    shell.width = width;
                    cx.notify();
                });
            })
            .expect("window alive");
    }

    fn events(&mut self) -> Vec<DocumentEvent> {
        let handle = self.any();
        self.cx
            .update_window(handle, |view, _, cx| {
                let shell = view.downcast::<Shell>().expect("shell");
                shell.update(cx, |shell, _| std::mem::take(&mut shell.events))
            })
            .expect("window alive")
    }
}

/// The pixel at a CSS point, for a 200 px wide window.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "test coordinates are small and positive"
)]
fn at(image: &RgbaImage, x: f32, y: f32) -> [u8; 3] {
    let scale = image.width() as f32 / 200.0;
    let [red, green, blue, _] = image.get_pixel((x * scale) as u32, (y * scale) as u32).0;
    [red, green, blue]
}

fn near(got: [u8; 3], want: [u8; 3]) -> bool {
    got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 3)
}

#[test]
fn a_filling_document_sits_between_native_elements() {
    let mut h = Harness::new(
        "<body></body>",
        "body{background:#0000ff;height:500px}",
        Sizing::Fill,
    );
    let shot = h.shot();
    assert!(
        near(at(&shot, 100.0, 20.0), [255, 0, 0]),
        "native bar on top"
    );
    assert!(
        near(at(&shot, 100.0, 100.0), [0, 0, 255]),
        "the document below it"
    );
    // The document fills what the column leaves and is clipped there, so the native bar after
    // it is still on screen at the bottom.
    assert!(
        near(at(&shot, 100.0, 185.0), [0, 255, 0]),
        "native bar at the bottom"
    );
}

#[test]
fn a_content_height_document_is_as_tall_as_its_content() {
    // The document has no doctype, so with the quirks-mode rules on it is a quirks-mode
    // document, whose body fills the viewport. A content-height document is laid out into a
    // box of its own rather than into the viewport, so the rule has no viewport to fill and
    // the document is as tall as its content. Without the rules the document is laid out by
    // the CSS rules alone, which makes it as tall as its content too.
    let mut h = Harness::new(
        "<div></div>",
        "div{height:50px;background:#0000ff}",
        Sizing::ContentHeight,
    );
    let shot = h.shot();
    assert!(
        near(at(&shot, 100.0, 60.0), [0, 0, 255]),
        "document at 40..90"
    );
    assert!(
        near(at(&shot, 100.0, 100.0), [0, 255, 0]),
        "native bar right after it"
    );
    assert!(
        near(at(&shot, 100.0, 130.0), [255, 255, 255]),
        "nothing after the bar"
    );
}

#[cfg(feature = "quirks-mode")]
#[test]
fn a_filling_document_without_a_doctype_fills_the_viewport() {
    // A page without a doctype is a quirks-mode page: its body fills the viewport, as it does
    // in Chrome. A page with a doctype is a standards-mode page, and its body is as tall as
    // its content.
    //
    // What shows the body's height is the child the body stretches, not the body's own
    // background: a body's background propagates to the canvas, so it covers the viewport
    // whatever the body's height is.
    let css = "body{display:flex}body>div{background:#0000ff;width:100%}";
    let mut quirks = Harness::new("<body><div></div></body>", css, Sizing::Fill);
    let shot = quirks.shot();
    assert!(
        near(at(&shot, 100.0, 60.0), [0, 0, 255]),
        "the body fills the viewport"
    );

    let mut standards = Harness::new("<!doctype html><body><div></div></body>", css, Sizing::Fill);
    let shot = standards.shot();
    assert!(
        near(at(&shot, 100.0, 60.0), [255, 255, 255]),
        "the body is as tall as its content"
    );
}

#[test]
fn idle_frames_do_no_work_and_a_resize_one_resolve() {
    let mut h = Harness::new("<p>hi</p>", "p{color:#123456}", Sizing::Fill);
    let first = h.frame();
    assert_eq!(first.present.resolves, 1, "{first:?}");
    for _ in 0..3 {
        let idle = h.frame();
        assert_eq!(idle.present.resolves, 1);
        assert_eq!(idle.present.builds, 1);
    }
    h.set_width(150.0);
    let resized = h.frame();
    assert_eq!(resized.present.resolves, 2, "one resolve for the resize");
    assert_eq!(resized.present.media_changes, 2);
    let after = h.frame();
    assert_eq!(after.present.resolves, 2);
}

#[test]
fn edits_through_the_handle_and_variables_show_on_the_next_frame() {
    let mut h = Harness::new(
        "<div id=box></div>",
        "div{height:100px;background:var(--fill,#ff0000)}",
        Sizing::Fill,
    );
    assert!(near(at(&h.shot(), 100.0, 60.0), [255, 0, 0]));
    let page = h.page.clone();
    h.cx.update(|cx| page.update(cx, |page, cx| page.set_variable("--fill", "#0000ff", cx)))
        .expect("sets");
    assert!(near(at(&h.shot(), 100.0, 60.0), [0, 0, 255]));
    let handle = h.cx.update(|cx| page.read(cx).handle());
    let found =
        h.cx.update(|cx| handle.query_selector(cx, "#box"))
            .expect("parses");
    let node = found.expect("found");
    h.cx.update(|cx| {
        handle.update(cx, |doc| {
            doc.set_style_property(node, "background", "#00ff00")
        })
    })
    .expect("styles");
    assert!(near(at(&h.shot(), 100.0, 60.0), [0, 255, 0]));
    let events = h.events();
    let presented = events
        .iter()
        .filter(|e| matches!(e, DocumentEvent::Presented { revision: _ }))
        .count();
    assert_eq!(presented, 3, "{events:?}");
}

#[test]
fn fixed_and_absolute_boxes_inside_an_opacity_wrapper_paint_at_half_opacity() {
    let mut h = Harness::new(
        "<div id=wrap><div id=fixed></div><div id=tip></div></div><div id=after></div>",
        "#wrap{opacity:.5;height:10px}\
         #fixed{position:fixed;left:0;top:20px;width:40px;height:40px;background:#ff0000}\
         #tip{position:absolute;left:100px;top:20px;width:40px;height:40px;background:#0000ff}",
        Sizing::Fill,
    );
    let shot = h.shot();
    // The document starts 40 px down, below the native bar.
    assert!(
        near(at(&shot, 20.0, 80.0), [255, 128, 128]),
        "{:?}",
        at(&shot, 20.0, 80.0)
    );
    assert!(
        near(at(&shot, 120.0, 80.0), [128, 128, 255]),
        "{:?}",
        at(&shot, 120.0, 80.0)
    );
}

#[test]
fn scrolling_a_container_moves_its_content_on_screen() {
    let mut h = Harness::new(
        "<div id=s><div id=a></div><div id=b></div></div>",
        "#s{height:60px;overflow:auto}#a{height:60px;background:#ff0000}\
         #b{height:60px;background:#0000ff}",
        Sizing::Fill,
    );
    assert!(near(at(&h.shot(), 100.0, 70.0), [255, 0, 0]));
    let page = h.page.clone();
    let handle = h.cx.update(|cx| page.read(cx).handle());
    let node =
        h.cx.update(|cx| handle.query_selector(cx, "#s"))
            .expect("parses")
            .expect("found");
    h.cx.update(|cx| handle.update(cx, |doc| doc.scroll_to(node, Point::new(Px(0.0), Px(60.0)))))
        .expect("scrolls");
    assert!(near(at(&h.shot(), 100.0, 70.0), [0, 0, 255]));
}

/// A native view that fills itself with one colour.
struct Solid(u32);

impl Render for Solid {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div().size_full().bg(rgb(self.0))
    }
}

#[test]
fn slots_a_view_paints_under_content_stacked_above_it_and_takes_group_opacity() {
    let mut h = Harness::new(
        "<gpui-view name=v></gpui-view><div class=over></div>\
         <gpui-view name=w class=half></gpui-view>",
        "gpui-view{height:60px}.half{opacity:0.5}\
         .over{position:absolute;top:20px;left:0;width:60px;height:20px;background:#0000ff}",
        Sizing::Fill,
    );
    let page = h.page.clone();
    h.cx.update(|cx| {
        let (v, w) = (cx.new(|_| Solid(0xff_00_ff)), cx.new(|_| Solid(0xff_00_ff)));
        page.update(cx, |page, cx| {
            page.mount("v", v, cx).expect("valid");
            page.mount("w", w, cx).expect("valid");
        });
    });
    let shot = h.shot();
    // The document starts under the 40 px native bar.
    assert!(
        near(at(&shot, 150.0, 70.0), [255, 0, 255]),
        "the view fills its slot"
    );
    assert!(
        near(at(&shot, 30.0, 70.0), [0, 0, 255]),
        "a box positioned over the slot paints above the view"
    );
    let half = at(&shot, 150.0, 130.0);
    assert!(
        near(half, [255, 128, 255]) || near(half, [255, 127, 255]),
        "half opacity over white: {half:?}"
    );
}

#[test]
#[cfg(target_os = "macos")]
fn window_bundled_fonts_are_registered_with_gpui() {
    const FAMILY: &str = "Sparklemotion Window CoreText";
    let text = text_system();
    let mut cx = HeadlessAppContext::with_platform(
        text,
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    let font = crate::adapters::secondary::test_font::ttf_boxes(FAMILY);
    cx.update(|cx| crate::adapters::primary::theme::register_fonts(vec![font], cx))
        .expect("registers");
    let names = cx.update(|cx| cx.text_system().all_font_names());
    assert!(names.iter().any(|name| name == FAMILY), "{names:?}");
}

/// The platform's own text system, as the shipped app would shape with.
fn text_system() -> Arc<dyn gpui::PlatformTextSystem> {
    #[cfg(target_os = "macos")]
    {
        Arc::new(gpui_apple::AppleTextSystem::new())
    }
    #[cfg(target_os = "linux")]
    {
        Arc::new(gpui_wgpu::CosmicTextSystem::new("IBM Plex Sans"))
    }
}
