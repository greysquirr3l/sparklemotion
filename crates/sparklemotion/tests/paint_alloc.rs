//! PERF-12: painting an unchanged display list again allocates no new resources.
//!
//! dhat replaces the global allocator here, so this binary holds one test and nothing else
//! allocates while it measures. The list holds a 256 x 256 image, a glyph run in a system font,
//! a radial gradient (approximated natively) and a border. The first frame copies the image
//! once (256 KiB, swapped to BGRA in place) and registers no font (Helvetica is installed).
//! Every later frame must allocate less than one copy of the image, and five of them must leave
//! the live heap within 16 KiB of where they found it.
#![cfg(any(target_os = "macos", target_os = "linux"))]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyWindowHandle, AppContext as _, Context, HeadlessAppContext, IntoElement, ParentElement as _,
    Render, Styled as _, Window, div, px, size, white,
};
use read_fonts::{FontRef, TableProvider as _};
use sparklemotion::adapters::primary::paint::{DisplayListElement, Painter};
use sparklemotion::domain::border::{BorderItem, BorderSide, BorderStyle};
use sparklemotion::domain::color::{ColorSpace, Rgba};
use sparklemotion::domain::display_list::DisplayList;
use sparklemotion::domain::fill::{ColorStop, ColorStops, Fill, FillItem, RadialGradient, Repeat};
use sparklemotion::domain::font::{FontMetadata, FontSynthesis};
use sparklemotion::domain::geometry::{CornerRadii, Point, Px, Rect, RoundedRect, Size};
use sparklemotion::domain::ids::{GlyphId, NodeId};
use sparklemotion::domain::image::{ImageFit, ImageItem};
use sparklemotion::domain::item::DisplayItem;
use sparklemotion::domain::resources::{FontData, ImageData, Resource, ResourceTable};
use sparklemotion::domain::text::{GlyphRunItem, PositionedGlyph};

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
mod paint {
    use super::*;

    const SIDE: u32 = 256;
    const IMAGE_BYTES: u64 = (SIDE as u64) * (SIDE as u64) * 4;
    const N: NodeId = NodeId(1);

    struct Root {
        list: Arc<DisplayList>,
        resources: Arc<ResourceTable>,
        painter: Rc<RefCell<Painter>>,
    }

    impl Render for Root {
        fn render(
            &mut self,
            _window: &mut Window,
            _cx: &mut Context<'_, Self>,
        ) -> impl IntoElement {
            div().size_full().bg(white()).child(DisplayListElement::new(
                Arc::clone(&self.list),
                Arc::clone(&self.resources),
                Rc::clone(&self.painter),
            ))
        }
    }

    /// A system face with Latin glyphs: Helvetica on macOS, a Latin face from the usual Linux font directories.
    fn system_font() -> (String, Vec<u8>) {
        const CANDIDATES: [(&str, &str); 4] = [
            ("Helvetica", "/System/Library/Fonts/Helvetica.ttc"),
            (
                "DejaVu Sans",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            ),
            ("DejaVu Sans", "/usr/share/fonts/TTF/DejaVuSans.ttf"),
            ("DejaVu Sans", "/usr/share/fonts/dejavu/DejaVuSans.ttf"),
        ];
        CANDIDATES
            .iter()
            .find_map(|(family, path)| Some(((*family).to_owned(), std::fs::read(path).ok()?)))
            .expect("a system font with Latin glyphs")
    }

    fn scene() -> (DisplayList, ResourceTable) {
        let mut table = ResourceTable::new();
        let pixels: Vec<u8> = (0..SIDE * SIDE)
            .flat_map(|i| [(i % 251) as u8, 64, 128, 255])
            .collect();
        let image = table.insert(Resource::Image(
            ImageData::rgba8(SIDE, SIDE, pixels.into()).unwrap(),
        ));
        let (family, bytes) = system_font();
        let glyph_of = |c: char| {
            let font = FontRef::from_index(&bytes, 0).unwrap();
            font.cmap().unwrap().map_codepoint(c).unwrap().to_u32()
        };
        let glyphs = ['H', 'i']
            .iter()
            .enumerate()
            .map(|(i, c)| PositionedGlyph {
                id: GlyphId(glyph_of(*c)),
                x: Px(f32::from(u8::try_from(i).unwrap()) * 12.0),
                y: Px(0.0),
            })
            .collect();
        let metadata = FontMetadata {
            family_name: Some(family),
            ..FontMetadata::default()
        };
        let font = table.insert(Resource::Font(
            FontData::with_metadata(bytes.into(), 0, metadata).unwrap(),
        ));
        let stops = ColorStops::new(vec![
            ColorStop {
                offset: 0.0,
                color: Rgba::srgb(1.0, 0.0, 0.0, 1.0),
            },
            ColorStop {
                offset: 1.0,
                color: Rgba::srgb(0.0, 0.0, 1.0, 1.0),
            },
        ])
        .unwrap();
        let side = BorderSide {
            width: Px(2.0),
            style: BorderStyle::Solid,
            color: Rgba::BLACK,
        };
        let items = vec![
            DisplayItem::Image(ImageItem {
                node: N,
                resource: image,
                rect: Rect::from_xywh(0.0, 0.0, 32.0, 32.0),
                fit: ImageFit::Fill,
                radii: CornerRadii::ZERO,
            }),
            DisplayItem::Fill(FillItem {
                node: N,
                shape: RoundedRect::square(Rect::from_xywh(32.0, 0.0, 32.0, 32.0)),
                fill: Fill::Radial(RadialGradient {
                    center: Point::new(Px(16.0), Px(16.0)),
                    radii: Size::new(Px(16.0), Px(16.0)),
                    stops,
                    space: ColorSpace::Srgb,
                    repeat: Repeat::Clamp,
                }),
            }),
            DisplayItem::Border(BorderItem {
                node: N,
                shape: RoundedRect::square(Rect::from_xywh(2.0, 34.0, 60.0, 28.0)),
                top: side,
                right: side,
                bottom: side,
                left: side,
            }),
            DisplayItem::GlyphRun(GlyphRunItem {
                node: N,
                font,
                synthesis: FontSynthesis::NONE,
                variations: Arc::from([]),
                size: Px(16.0),
                origin: Point::new(Px(8.0), Px(54.0)),
                glyphs,
                color: Rgba::BLACK,
                decorations: Vec::new(),
                shadows: Arc::from([]),
            }),
        ];
        (DisplayList::new(items).unwrap(), table)
    }

    fn frame(cx: &mut HeadlessAppContext, handle: AnyWindowHandle) {
        cx.update_window(handle, |_, window, _| window.refresh())
            .unwrap();
        cx.run_until_parked();
        let shot = cx.capture_screenshot(handle).unwrap();
        assert!(shot.width() > 0);
    }

    #[test]
    fn paint_unchanged_frames_allocate_no_new_resources() {
        let _profiler = dhat::Profiler::builder().testing().build();
        let text = text_system();
        let mut cx = HeadlessAppContext::with_platform(
            text,
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        let (list, resources) = scene();
        let painter = Rc::new(RefCell::new(Painter::new()));
        let shared = Rc::clone(&painter);
        let (list, resources) = (Arc::new(list), Arc::new(resources));
        // Opening the window paints the first frame.
        let before = dhat::HeapStats::get();
        let window = cx
            .open_window(size(px(64.0), px(64.0)), move |_, cx| {
                cx.new(|_| Root {
                    list,
                    resources,
                    painter: shared,
                })
            })
            .unwrap();
        let handle: AnyWindowHandle = window.into();
        let first = dhat::HeapStats::get();
        let first_bytes = first.total_bytes - before.total_bytes;
        let stats_first = painter.borrow().stats();
        assert_eq!(stats_first.frames, 1, "the window painted once on opening");
        assert!(
            first_bytes >= IMAGE_BYTES,
            "the first frame decodes the image: {first_bytes}"
        );
        assert_eq!(stats_first.image_decodes, 1);

        // Let GPUI's caches settle, then measure steady frames.
        frame(&mut cx, handle);
        let settled = dhat::HeapStats::get();
        let settled_live = settled.curr_bytes;
        let mut previous = settled;
        for _ in 0..5 {
            frame(&mut cx, handle);
            let now = dhat::HeapStats::get();
            let allocated = now.total_bytes - previous.total_bytes;
            assert!(
                allocated < IMAGE_BYTES,
                "an unchanged frame allocated {allocated} bytes"
            );
            previous = now;
        }
        let growth = previous.curr_bytes.saturating_sub(settled_live);
        assert!(
            growth < 16 * 1024,
            "the live heap grew {growth} bytes over five unchanged frames"
        );

        let stats = painter.borrow().stats();
        assert!(stats.frames > stats_first.frames);
        assert_eq!(
            stats.image_decodes, stats_first.image_decodes,
            "no image decoded again"
        );
        assert_eq!(
            stats.font_registrations, stats_first.font_registrations,
            "no font registered"
        );
        assert_eq!(stats.cached_images, 1);
        assert_eq!(
            painter.borrow_mut().take_report().len(),
            1,
            "only the gradient approximation"
        );
    }
}
