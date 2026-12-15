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
    const FAMILY: &str = "Sparklemotion Window Bundled";
    let page = format!("<p style='font-family:\"{FAMILY}\"'>bundled</p>");
    assert_ne!(first_run_family(&page).as_deref(), Some(FAMILY));
    let cx = TestAppContext::single();
    let font = crate::adapters::secondary::test_font::ttf_boxes(FAMILY);
    cx.update(|cx| crate::adapters::primary::theme::register_fonts(vec![font], cx))
        .expect("registers");
    assert_eq!(first_run_family(&page).as_deref(), Some(FAMILY));
}

type Events = Rc<std::cell::RefCell<Vec<super::DocumentEvent>>>;

/// A window holding one document, subscribed to its events from the start, as an app would.
struct Frame {
    page: Entity<HtmlDocument>,
}

impl Render for Frame {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div().size_full().child(self.page.clone())
    }
}

/// A document alone in a test window, with the events it emitted.
fn chrome<'a>(
    cx: &'a mut TestAppContext,
    html: &'static str,
) -> (Entity<HtmlDocument>, Events, &'a mut VisualTestContext) {
    let events: Events = Rc::default();
    let seen = Rc::clone(&events);
    let (frame, vcx) = cx.add_window_view(move |_, cx| {
        let page = cx.new(|cx| HtmlDocument::new(html, "", cx).expect("parses"));
        cx.subscribe(&page, move |_, _, event: &super::DocumentEvent, _| {
            seen.borrow_mut().push(event.clone());
        })
        .detach();
        Frame { page }
    });
    vcx.run_until_parked();
    let page = vcx.read(|cx| frame.read(cx).page.clone());
    (page, events, vcx)
}

#[test]
fn window_app_region_drag_reports_drag_areas_without_their_no_drag_holes() {
    let mut cx = TestAppContext::single();
    let (page, _, vcx) = chrome(
        &mut cx,
        "<body style='margin:0'><header style='app-region:drag;height:40px;display:flex'>\
         <span style='flex:1'>Title</span>\
         <button style='app-region:no-drag;width:60px;height:40px;border:0;padding:0'>x</button>\
         </header><main>content</main></body>",
    );
    let areas = vcx.read(|cx| page.read(cx).drag_areas(cx));
    let at = |x: f32, y: f32| areas.iter().any(|a| a.contains(&gpui::point(px(x), px(y))));
    assert!(at(20.0, 20.0), "the titlebar drags: {areas:?}");
    assert!(!at(
        f32::from(
            areas
                .iter()
                .map(gpui::Bounds::right)
                .max()
                .unwrap_or(px(0.0))
        ) + 10.0,
        20.0
    ));
    assert!(!at(20.0, 60.0), "the content does not");
    let width: f32 = areas.iter().map(|a| f32::from(a.size.width)).sum();
    let window = vcx.read(|cx| page.read(cx).model.read(cx).origin());
    assert_eq!(window, gpui::point(px(0.0), px(0.0)));
    // The window is 1024 wide in the test platform; the button's 60 px are cut out.
    assert!(
        width > 0.0 && areas.iter().all(|a| a.size.height == px(40.0)),
        "{areas:?}"
    );
}

#[test]
fn window_a_material_over_an_opaque_background_is_reported_once() {
    let mut cx = TestAppContext::single();
    let (_, events, vcx) = chrome(
        &mut cx,
        "<meta name=sparklemotion-window-material content=blurred><style>body { background: white }</style>",
    );
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    let warnings = events
        .borrow()
        .iter()
        .filter(|e| matches!(e, super::DocumentEvent::Warning(_)))
        .count();
    assert_eq!(warnings, 1);
}

fn root_has(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, attribute: &str) -> bool {
    vcx.read(|cx| {
        page.read(cx).handle().read(cx, |doc| {
            doc.root()
                .and_then(|root| doc.attribute(root, attribute).ok().flatten())
                .is_some()
        })
    })
}

#[test]
fn window_visibility_activation_and_fullscreen_reach_the_document() {
    use super::DocumentEvent;
    use crate::domain::window::Visibility;

    let mut cx = TestAppContext::single();
    let (page, events, vcx) = chrome(
        &mut cx,
        "<body style='margin:0'><video id=player style='width:200px;height:100px'></video></body>",
    );
    vcx.simulate_visibility_change(gpui::WindowVisibility::Hidden);
    vcx.run_until_parked();
    assert!(root_has(&page, vcx, "data-sparklemotion-window-hidden"));
    vcx.simulate_visibility_change(gpui::WindowVisibility::Visible);
    vcx.update(|window, _| window.activate_window());
    vcx.run_until_parked();
    assert!(!root_has(&page, vcx, "data-sparklemotion-window-inactive"));
    vcx.deactivate_window();
    vcx.run_until_parked();
    assert!(!root_has(&page, vcx, "data-sparklemotion-window-hidden"));
    assert!(root_has(&page, vcx, "data-sparklemotion-window-inactive"));

    let player = vcx.read(|cx| {
        page.read(cx)
            .handle()
            .query_selector(cx, "#player")
            .expect("parses")
            .expect("found")
    });
    vcx.update(|window, cx| {
        page.update(cx, |page, cx| page.request_fullscreen(player, window, cx))
    })
    .expect("requests");
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    assert!(vcx.update(|window, _| window.is_fullscreen()));
    assert!(root_has(&page, vcx, "data-sparklemotion-window-fullscreen"));
    let (rect, viewport) = vcx.read(|cx| {
        let handle = page.read(cx).handle();
        let rect = handle
            .read(cx, |doc| doc.rect_of(player))
            .expect("laid out");
        let root = handle
            .read(cx, crate::adapters::secondary::engine::EngineDocument::root)
            .expect("root");
        let viewport = handle.read(cx, |doc| doc.rect_of(root)).expect("laid out");
        (rect, viewport)
    });
    assert_eq!(
        rect.size.width, viewport.size.width,
        "the player fills the window"
    );

    vcx.update(|window, cx| page.update(cx, |page, cx| page.exit_fullscreen(window, cx)))
        .expect("exits");
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    assert!(!vcx.update(|window, _| window.is_fullscreen()));
    let rect = vcx.read(|cx| {
        page.read(cx)
            .handle()
            .read(cx, |doc| doc.rect_of(player))
            .expect("laid out")
    });
    assert_eq!(rect.size.width.0, 200.0, "back in its place");

    let seen = events.borrow();
    assert!(seen.contains(&DocumentEvent::VisibilityChanged(Visibility::Hidden)));
    assert!(seen.contains(&DocumentEvent::VisibilityChanged(Visibility::Visible)));
    assert!(seen.contains(&DocumentEvent::ActiveChanged(false)));
    assert!(seen.contains(&DocumentEvent::FullscreenChanged(true)));
    assert!(seen.contains(&DocumentEvent::FullscreenChanged(false)));
}

#[test]
fn window_a_transparent_titlebar_leaves_room_for_the_window_buttons() {
    let titlebar = super::transparent_titlebar();
    assert!(titlebar.appears_transparent && titlebar.title.is_none());
    let mut cx = TestAppContext::single();
    let (page, _, vcx) = chrome(&mut cx, "<header>Title</header>");
    let inset = vcx.read(|cx| {
        page.read(cx).handle().read(cx, |doc| {
            let root = doc.root().expect("root");
            doc.computed_style(root, "--window-controls-inset")
        })
    });
    let want = if cfg!(target_os = "macos") {
        format!("{}px", super::WINDOW_CONTROLS_INSET)
    } else {
        "0px".to_owned()
    };
    assert_eq!(inset.expect("set").trim(), want);
}

const SPLIT: &str = "<style>
html, body { margin: 0; padding: 8px }
.split { display: inline-flex; gap: 2px; anchor-name: --split }
.split button { height: 40px; padding: 0 20px; border: 0 }
.split:has(+ :popover-open) .chev { rotate: 180deg }
.menu { position-anchor: --split; inset: auto; top: anchor(bottom); left: anchor(left);
        min-width: anchor-size(width); margin: 4px 0 0; padding: 6px; border: none }
</style>
<div class=split id=split><button id=save>Save</button><button id=chev class=chev popovertarget=m>v</button></div>
<div id=m popover class=menu><button id=draft>Save as draft</button></div>";

fn engine_rect(
    page: &Entity<HtmlDocument>,
    vcx: &VisualTestContext,
    id: &str,
) -> crate::domain::geometry::Rect {
    vcx.read(|cx| {
        page.read(cx).handle().read(cx, |doc| {
            let node = doc.element_by_id(id).expect("exists");
            doc.rect_of(node).expect("laid out")
        })
    })
}

fn chevron_turn(page: &Entity<HtmlDocument>, vcx: &VisualTestContext) -> f32 {
    vcx.read(|cx| {
        page.read(cx).handle().read(cx, |doc| {
            let node = doc.element_by_id("chev").expect("exists");
            doc.transform_of(node)
                .expect("styled")
                .map_or(0.0, |m| m.b.atan2(m.a).to_degrees().abs())
        })
    })
}

fn popover_open(page: &Entity<HtmlDocument>, vcx: &VisualTestContext) -> bool {
    vcx.read(|cx| {
        page.read(cx).handle().read(cx, |doc| {
            doc.is_popover_open(doc.element_by_id("m").expect("exists"))
        })
    })
}

fn click_at(vcx: &mut VisualTestContext, x: f32, y: f32) {
    vcx.simulate_click(gpui::point(px(x), px(y)), gpui::Modifiers::default());
    vcx.run_until_parked();
}

#[test]
fn window_popover_opens_at_its_anchor_and_closes_outside_or_on_escape() {
    let mut cx = TestAppContext::single();
    let (page, _, vcx) = chrome(&mut cx, SPLIT);
    let chev = engine_rect(&page, vcx, "chev");
    let (cx_, cy_) = (
        chev.origin.x.0 + chev.size.width.0 / 2.0,
        chev.origin.y.0 + chev.size.height.0 / 2.0,
    );
    click_at(vcx, cx_, cy_);
    assert!(popover_open(&page, vcx), "the chevron opens the menu");
    let (split, menu) = (
        engine_rect(&page, vcx, "split"),
        engine_rect(&page, vcx, "m"),
    );
    assert_eq!(menu.origin.x, split.origin.x, "at the anchor's left edge");
    assert_eq!(
        menu.origin.y.0,
        split.bottom().0 + 4.0,
        "under it, after the margin"
    );
    assert!(
        menu.size.width.0 >= split.size.width.0,
        "at least its width"
    );
    assert!(
        (chevron_turn(&page, vcx) - 180.0).abs() < 0.01,
        "the chevron turns"
    );

    // A click inside the menu keeps it; a click outside closes it.
    let draft = engine_rect(&page, vcx, "draft");
    click_at(vcx, draft.origin.x.0 + 4.0, draft.origin.y.0 + 4.0);
    assert!(popover_open(&page, vcx));
    click_at(vcx, 600.0, 400.0);
    assert!(!popover_open(&page, vcx), "a click outside closes it");
    assert!(
        chevron_turn(&page, vcx) < 0.01,
        "and the chevron turns back"
    );

    click_at(vcx, cx_, cy_);
    assert!(popover_open(&page, vcx));
    vcx.update(|window, cx| {
        let focus = page.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(!popover_open(&page, vcx), "Escape closes it");
}

#[test]
fn window_popover_open_and_anchor_positioning_are_supported() {
    let mut cx = TestAppContext::single();
    let (page, _, vcx) = chrome(&mut cx, "<p>x</p>");
    for condition in [
        "selector(:popover-open)",
        "selector(:open)",
        "(anchor-name: --a)",
        "(position-anchor: --a)",
        "(top: anchor(bottom))",
        "(min-width: anchor-size(width))",
        "(app-region: drag)",
    ] {
        let supported = vcx.read(|cx| {
            page.read(cx)
                .handle()
                .read(cx, |doc| doc.supports(condition))
        });
        assert!(supported, "{condition}");
    }
}
