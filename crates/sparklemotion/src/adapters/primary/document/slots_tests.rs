//! Native views in `<gpui-view>` slots, in a window of GPUI's test platform.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    AppContext as _, Bounds, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    Modifiers, ParentElement as _, Pixels, Render, StatefulInteractiveElement as _, Styled as _,
    TestAppContext, VisualTestContext, Window, canvas, div, point, px, size,
};

use super::{HtmlDocument, MountError};

/// A native view that records where GPUI laid it out, counts its clicks, and takes focus on
/// click.
struct Probe {
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    clicks: Rc<Cell<u32>>,
    focus: FocusHandle,
}

impl Render for Probe {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let bounds = Rc::clone(&self.bounds);
        let clicks = Rc::clone(&self.clicks);
        let focus = self.focus.clone();
        div()
            .id("probe")
            .size_full()
            .track_focus(&self.focus)
            .on_click(move |_, window, cx| {
                clicks.set(clicks.get() + 1);
                window.focus(&focus, cx);
            })
            .child(canvas(move |b, _, _| bounds.set(Some(b)), |_, (), _, _| {}).size_full())
            .child(cx.entity_id().to_string())
    }
}

struct Shell {
    page: Entity<HtmlDocument>,
    width: Rc<Cell<f32>>,
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div()
            .w(px(self.width.get()))
            .h(px(300.0))
            .child(self.page.clone())
    }
}

const SHELL: &str = "<body style='margin:0'><main id=grid style='display:grid;\
    grid-template-columns:100px 1fr;grid-template-rows:40px 1fr;height:300px'>\
    <header style='grid-column:1/3'>Toolbar</header><nav id=side>Files</nav>\
    <gpui-view id=slot name=editor></gpui-view></main></body>";

struct Opened<'a> {
    page: Entity<HtmlDocument>,
    width: Rc<Cell<f32>>,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    clicks: Rc<Cell<u32>>,
    probe: Entity<Probe>,
    vcx: &'a mut VisualTestContext,
}

fn open<'a>(cx: &'a mut TestAppContext, html: &'static str) -> Opened<'a> {
    let width = Rc::new(Cell::new(400.0));
    let bounds = Rc::new(Cell::new(None));
    let clicks = Rc::new(Cell::new(0));
    let made: Rc<RefCell<Option<Entity<Probe>>>> = Rc::default();
    let (shell, vcx) = cx.add_window_view({
        let (width, bounds, clicks, made) = (
            Rc::clone(&width),
            Rc::clone(&bounds),
            Rc::clone(&clicks),
            Rc::clone(&made),
        );
        move |_, cx| {
            let page = HtmlDocument::new(html, "", cx).expect("parses");
            let page = cx.new(|_| page);
            let probe = cx.new(|cx| Probe {
                bounds,
                clicks,
                focus: cx.focus_handle(),
            });
            page.update(cx, |page, cx| page.mount("editor", probe.clone(), cx))
                .expect("a valid name");
            *made.borrow_mut() = Some(probe);
            Shell { page, width }
        }
    });
    vcx.run_until_parked();
    let page = vcx.read(|cx| shell.read(cx).page.clone());
    let probe = made.borrow().clone().expect("made");
    Opened {
        page,
        width,
        bounds,
        clicks,
        probe,
        vcx,
    }
}

/// The slot's content box in window coordinates, as the document laid it out last.
fn slot_box(page: &Entity<HtmlDocument>, vcx: &VisualTestContext) -> Bounds<Pixels> {
    vcx.read(|cx| {
        let handle = page.read(cx).handle();
        let node = handle
            .query_selector(cx, "#slot")
            .expect("parses")
            .expect("found");
        let rect = handle.read(cx, |doc| doc.rect_of(node)).expect("laid out");
        let origin = page.read(cx).model.read(cx).origin();
        Bounds {
            origin: point(
                origin.x + px(rect.origin.x.0),
                origin.y + px(rect.origin.y.0),
            ),
            size: size(px(rect.size.width.0), px(rect.size.height.0)),
        }
    })
}

#[test]
fn slots_a_view_is_laid_out_at_its_slot_by_css() {
    let mut cx = TestAppContext::single();
    let o = open(&mut cx, SHELL);
    let at = o.bounds.get().expect("the view was laid out");
    assert_eq!(at, slot_box(&o.page, o.vcx));
    assert_eq!(
        at.origin,
        point(px(100.0), px(40.0)),
        "beside the sidebar, under the toolbar"
    );
    assert_eq!(at.size, size(px(300.0), px(260.0)), "the rest of the grid");
}

#[test]
fn slots_a_view_follows_a_resize_in_the_same_frame() {
    let mut cx = TestAppContext::single();
    let o = open(&mut cx, SHELL);
    for width in [600.0, 250.0, 480.0] {
        o.width.set(width);
        o.vcx.update(|window, _| window.refresh());
        o.vcx.run_until_parked();
        let at = o.bounds.get().expect("laid out");
        // The probe was laid out in the frame that laid the document out at this width.
        assert_eq!(at, slot_box(&o.page, o.vcx), "at {width}");
        assert_eq!(at.size.width, px(width - 100.0));
    }
}

#[test]
fn slots_clicks_reach_the_view_and_not_the_document() {
    let mut cx = TestAppContext::single();
    let o = open(&mut cx, SHELL);
    let document_clicks = Rc::new(Cell::new(0));
    let seen = Rc::clone(&document_clicks);
    o.vcx
        .update(|_, cx| {
            o.page.update(cx, |page, cx| {
                page.on_click("main", move |_, _, _| seen.set(seen.get() + 1), cx)
            })
        })
        .expect("a valid selector");
    o.vcx
        .simulate_click(point(px(200.0), px(150.0)), Modifiers::default());
    o.vcx.run_until_parked();
    assert_eq!(o.clicks.get(), 1, "the view got the click");
    assert_eq!(document_clicks.get(), 0, "the document did not");
    let focused = o
        .vcx
        .update(|window, cx| o.probe.read(cx).focus.is_focused(window));
    assert!(
        focused,
        "the view took focus, and the document did not take it back"
    );
    // The document around the slot still gets its own clicks.
    o.vcx
        .simulate_click(point(px(50.0), px(150.0)), Modifiers::default());
    o.vcx.run_until_parked();
    assert_eq!(document_clicks.get(), 1);
    assert_eq!(o.clicks.get(), 1);
}

#[test]
fn slots_a_reported_size_sizes_the_box_until_css_does() {
    let mut cx = TestAppContext::single();
    let o = open(
        &mut cx,
        "<body style='margin:0'><gpui-view id=slot name=editor></gpui-view></body>",
    );
    o.vcx
        .update(|_, cx| {
            let probe = o.probe.clone();
            o.page.update(cx, |page, cx| {
                page.mount_with_size("editor", probe, size(px(120.0), px(48.0)), cx)
            })
        })
        .expect("mounts");
    o.vcx.run_until_parked();
    assert_eq!(
        o.bounds.get().map(|b| b.size),
        Some(size(px(120.0), px(48.0)))
    );
    let gone = o
        .vcx
        .update(|_, cx| o.page.update(cx, |page, cx| page.unmount("editor", cx)))
        .expect("unmounts");
    assert!(gone.is_some());
    let bad = o.vcx.update(|_, cx| {
        let probe = o.probe.clone();
        o.page
            .update(cx, |page, cx| page.mount("no spaces", probe, cx))
    });
    assert!(matches!(bad, Err(MountError::Name(_))));
}

#[test]
fn slots_a_mount_without_a_size_clears_the_one_before_it() {
    let mut cx = TestAppContext::single();
    let o = open(
        &mut cx,
        "<body style='margin:0'><gpui-view id=slot name=editor></gpui-view></body>",
    );
    o.vcx
        .update(|_, cx| {
            let probe = o.probe.clone();
            o.page.update(cx, |page, cx| {
                page.mount_with_size("editor", probe, size(px(120.0), px(48.0)), cx)
            })
        })
        .expect("mounts");
    o.vcx.run_until_parked();
    assert_eq!(
        o.bounds.get().map(|b| b.size),
        Some(size(px(120.0), px(48.0)))
    );
    // A view that reports no size leaves the box to CSS.
    o.vcx
        .update(|_, cx| {
            let probe = o.probe.clone();
            o.page
                .update(cx, |page, cx| page.mount("editor", probe, cx))
        })
        .expect("mounts");
    o.vcx.run_until_parked();
    assert_eq!(
        o.bounds.get().map(|b| b.size),
        Some(size(px(400.0), px(0.0))),
        "the reported size is gone"
    );
}
