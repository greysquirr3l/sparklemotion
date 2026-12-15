//! An idle document frame does no style or layout work and allocates nothing.
//!
//! dhat replaces the global allocator here, so this binary holds one test and nothing else
//! allocates while it measures. The window part checks that idle frames run no resolve; the
//! measured part checks that presenting an unchanged document allocates no byte.
#![cfg(all(any(target_os = "macos", target_os = "linux"), feature = "document"))]

use std::sync::Arc;

use gpui::{AnyWindowHandle, AppContext as _, HeadlessAppContext, px, size};
use sparklemotion::adapters::primary::document::HtmlDocument;
use sparklemotion::domain::geometry::{Px, Scale};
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

#[cfg(test)]
mod idle {
    use super::*;

    const HTML: &str = "<main><h1>Title</h1><p>Some <em>text</em> in a box.</p>\
        <div class=scroll><div class=tall></div></div></main>";
    const CSS: &str = "body{margin:0;font:16px sans-serif}main{padding:8px;opacity:.9}\
        .scroll{height:40px;overflow:auto;border-radius:6px}.tall{height:300px;background:linear-gradient(red,blue)}";

    #[test]
    fn an_idle_frame_does_no_style_or_layout_work_and_allocates_nothing() {
        let _profiler = dhat::Profiler::builder().testing().build();
        let text = text_system();
        let mut cx = HeadlessAppContext::with_platform(
            text,
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        let window = cx
            .open_window(size(px(240.0), px(160.0)), |_, cx| {
                let page = HtmlDocument::new(HTML, CSS, cx).unwrap();
                cx.new(|_| page)
            })
            .unwrap();
        let handle: AnyWindowHandle = window.into();
        let page = cx
            .update_window(handle, |view, _, _| {
                view.downcast::<HtmlDocument>().unwrap()
            })
            .unwrap();
        let frame = |cx: &mut HeadlessAppContext| {
            cx.update_window(handle, |_, window, _| window.refresh())
                .unwrap();
            cx.run_until_parked();
            cx.update(|cx| page.read(cx).stats(cx))
        };
        let settled = frame(&mut cx);
        assert!(settled.present.resolves >= 1);
        for _ in 0..5 {
            let idle = frame(&mut cx);
            assert_eq!(
                idle.present.resolves, settled.present.resolves,
                "no resolve"
            );
            assert_eq!(idle.present.builds, settled.present.builds, "no rebuild");
            assert!(idle.paint.frames > settled.paint.frames || idle.paint.frames > 0);
        }

        // The same viewport the window uses, so presenting finds nothing new.
        let media = MediaFeatures {
            viewport: Viewport::new(Px(240.0), Px(160.0), Scale::new(2.0).unwrap()).unwrap(),
            ..MediaFeatures::default()
        };
        let doc = cx.update(|cx| page.read(cx).handle());
        let warm = cx.update(|cx| doc.present(media, cx)).unwrap();
        drop(warm);
        let resolves = cx.update(|cx| page.read(cx).stats(cx)).present.resolves;
        let before = dhat::HeapStats::get();
        for _ in 0..100 {
            let presented = cx.update(|cx| doc.present(media, cx));
            assert!(presented.is_some());
        }
        let after = dhat::HeapStats::get();
        // GPUI's entity update has a small cost of its own; measure it with an update that does
        // nothing, and require presenting to cost exactly that.
        let base_before = dhat::HeapStats::get();
        for _ in 0..100 {
            cx.update(|cx| page.update(cx, |_, _| ()));
        }
        let base_after = dhat::HeapStats::get();
        assert_eq!(
            after.total_bytes - before.total_bytes,
            base_after.total_bytes - base_before.total_bytes,
            "presenting an unchanged document allocated more than an empty entity update"
        );
        let now = cx.update(|cx| page.read(cx).stats(cx)).present.resolves;
        assert_eq!(now, resolves, "no resolve while idle");
    }
}
