//! PERF-12: the frames that do work allocate a bounded amount.
//!
//! dhat replaces the global allocator here, so this binary holds its tests and nothing else
//! allocates while they measure. Each test measures a shape of frame that an application runs
//! constantly and says how much it may allocate:
//!
//! - a hover restyle, which is what moving the pointer over a list costs,
//! - a scroll, which is what turning a wheel costs.
//!
//! A frame that allocates more than its budget has found something new: a cache that grew
//! without bound, a work list that is rebuilt every frame, or an intermediate that is kept
//! alive. The budgets are generous enough to survive a change in the engine's internals and
//! tight enough to catch a runaway.
#![cfg(all(any(target_os = "macos", target_os = "linux"), feature = "document"))]

use std::sync::Arc;

use gpui::{AnyWindowHandle, AppContext as _, HeadlessAppContext, px, size};
use sparklemotion::adapters::primary::document::{DocumentHandle, HtmlDocument};
use sparklemotion::domain::element_state::ElementState;
use sparklemotion::domain::geometry::{Point, Px, Scale};
use sparklemotion::domain::viewport::{MediaFeatures, Viewport};

/// The platform's own text system, as the shipped app would shape with.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn text_system() -> std::sync::Arc<dyn gpui::PlatformTextSystem> {
    #[cfg(target_os = "macos")]
    {
        std::sync::Arc::new(gpui_apple::AppleTextSystem::new())
    }
    #[cfg(target_os = "linux")]
    {
        std::sync::Arc::new(gpui_wgpu::CosmicTextSystem::new("IBM Plex Sans"))
    }
}

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

/// Inside a test module so the test-only allowances (`unwrap`, `expect`) cover the helpers too.
#[cfg(test)]
mod alloc {
    use super::*;

    /// A list of rows that restyle when the pointer is over them.
    const LIST_HTML: &str = "<ul id=list><li id=row0 class=row>One</li>\
        <li id=row1 class=row>Two</li><li id=row2 class=row>Three</li></ul>";

    const LIST_CSS: &str = "body{margin:0;font:15px sans-serif}#list{list-style:none;margin:0}\
        .row{padding:6px 12px}.row:hover{background:#dce8ff;font-weight:600}";

    /// A tall page inside a box that scrolls.
    const SCROLL_HTML: &str = "<div id=scroller><div id=content><p id=line0>One</p>\
        <p id=line1>Two</p><p id=line2>Three</p><p id=line3>Four</p></div></div>";

    const SCROLL_CSS: &str = "body{margin:0;font:14px sans-serif}\
        #scroller{height:60px;width:200px;overflow-y:auto}#content{padding:4px}\
        #content p{margin:4px 0;height:20px}";

    /// The viewport the window uses.
    fn media() -> MediaFeatures {
        MediaFeatures {
            viewport: Viewport::new(Px(240.0), Px(160.0), Scale::new(2.0).unwrap()).unwrap(),
            ..MediaFeatures::default()
        }
    }

    /// Opens a window over `html` and `css`, and gives back the document's handle.
    fn open(cx: &mut HeadlessAppContext, html: &str, css: &str) -> DocumentHandle {
        let window = cx
            .open_window(size(px(240.0), px(160.0)), |_, cx| {
                let page = HtmlDocument::new(html, css, cx).unwrap();
                cx.new(|_| page)
            })
            .unwrap();
        let handle: AnyWindowHandle = window.into();
        let page = cx
            .update_window(handle, |view, _, _| {
                view.downcast::<HtmlDocument>().unwrap()
            })
            .unwrap();
        let doc = cx.update(|cx| page.read(cx).handle());
        // The first frame builds the layout, so the measurements below start from a settled
        // document rather than from the first frame.
        let warm = cx.update(|cx| doc.present(media(), cx));
        assert!(warm.is_some());
        doc
    }

    /// The bytes the last `frames` changed frames allocated, minus what the harness allocates.
    ///
    /// The harness allocates too: the entity update that carries the change, and the frame it
    /// hands back. The baseline measures the same number of frames with no change at all, so
    /// only the document's own allocations are counted.
    fn measure(
        cx: &mut HeadlessAppContext,
        doc: &DocumentHandle,
        frames: u64,
        change: impl Fn(&mut sparklemotion::adapters::secondary::engine::EngineDocument),
    ) -> u64 {
        // The baseline: the same number of frames with no change at all.
        let base_before = dhat::HeapStats::get();
        for _ in 0..frames {
            cx.update(|cx| doc.present(media(), cx));
        }
        let base_after = dhat::HeapStats::get();
        let baseline = base_after
            .total_bytes
            .saturating_sub(base_before.total_bytes);

        let before = dhat::HeapStats::get();
        for _ in 0..frames {
            cx.update(|cx| doc.update(cx, |doc| change(doc)));
            cx.update(|cx| doc.present(media(), cx));
        }
        let after = dhat::HeapStats::get();
        let total = after.total_bytes.saturating_sub(before.total_bytes);
        total.saturating_sub(baseline)
    }

    #[test]
    fn the_frames_that_do_work_allocate_a_bounded_amount() {
        // dhat allows one profiler per process, so both measurements run under it.
        let _profiler = dhat::Profiler::builder().testing().build();
        let text = text_system();
        let mut cx = HeadlessAppContext::with_platform(
            text,
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );

        let doc = open(&mut cx, LIST_HTML, LIST_CSS);
        // The pointer moves onto a row: a hover restyle of one row in a three-row list.
        let hover = measure(&mut cx, &doc, 50, |doc| {
            let row = doc.element_by_id("row0").expect("the row exists");
            doc.set_state(row, ElementState::Hover, true)
                .expect("the state");
        });
        // A restyle is a style change, a layout pass and a display list. It measured about
        // 70 KiB a frame; the budget is 256 KiB, so a change in the engine's internals does
        // not fail the gate but a runaway does.
        assert!(
            hover < 50 * 256 * 1024,
            "a hover restyle allocated {hover} bytes over 50 frames"
        );

        let doc = open(&mut cx, SCROLL_HTML, SCROLL_CSS);
        // The scroller moves a little each frame, the way a wheel turns it.
        let scroll = measure(&mut cx, &doc, 50, |doc| {
            let scroller = doc.element_by_id("scroller").expect("the scroller exists");
            doc.scroll_to(scroller, Point::new(Px(0.0), Px(4.0)))
                .expect("the scroller scrolls");
        });
        // A scroll moves the offset and rebuilds the list. It measured about 27 KiB a frame;
        // the budget is 128 KiB. A scroll must not grow with the number of frames, so the
        // budget is per frame rather than per document.
        assert!(
            scroll < 50 * 128 * 1024,
            "a scroll allocated {scroll} bytes over 50 frames"
        );
    }
}
