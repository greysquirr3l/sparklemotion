//! Rendering a display list headlessly and reading the pixels back.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyWindowHandle, AppContext as _, Context, HeadlessAppContext, IntoElement, ParentElement as _,
    Render, Styled as _, Window, WindowHandle, div, px, size, white,
};
use image::{Rgba, RgbaImage};

use crate::adapters::primary::paint::{Degraded, DisplayListElement, PaintStats, Painter};
use crate::domain::display_list::DisplayList;
use crate::domain::item::DisplayItem;
use crate::domain::resources::ResourceTable;

pub(super) struct Root {
    pub(super) list: Arc<DisplayList>,
    pub(super) resources: Arc<ResourceTable>,
    pub(super) painter: Rc<RefCell<Painter>>,
}

impl Render for Root {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        div().size_full().bg(white()).child(DisplayListElement::new(
            Arc::clone(&self.list),
            Arc::clone(&self.resources),
            Rc::clone(&self.painter),
        ))
    }
}

/// A headless app with real text and a real renderer, and one window showing a list.
pub(super) struct Scene {
    pub(super) cx: HeadlessAppContext,
    pub(super) window: WindowHandle<Root>,
    pub(super) painter: Rc<RefCell<Painter>>,
    width: f32,
}

impl Scene {
    pub(super) fn new(items: Vec<DisplayItem>, resources: ResourceTable, w: f32, h: f32) -> Self {
        Self::with_painter(items, resources, Painter::new(), w, h)
    }

    pub(super) fn with_painter(
        items: Vec<DisplayItem>,
        resources: ResourceTable,
        painter: Painter,
        w: f32,
        h: f32,
    ) -> Self {
        let list = DisplayList::new(items).expect("balanced list");
        let text = text_system();
        let mut cx = HeadlessAppContext::with_platform(
            text,
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        let painter = Rc::new(RefCell::new(painter));
        let shared = Rc::clone(&painter);
        let list = Arc::new(list);
        let resources = Arc::new(resources);
        let window = cx
            .open_window(size(px(w), px(h)), move |_, cx| {
                cx.new(|_| Root {
                    list,
                    resources,
                    painter: shared,
                })
            })
            .expect("window opens");
        Self {
            cx,
            window,
            painter,
            width: w,
        }
    }

    fn any(&self) -> AnyWindowHandle {
        self.window.into()
    }

    /// Draws a frame and reads it back.
    pub(super) fn shot(&mut self) -> Shot {
        let handle = self.any();
        self.cx
            .update_window(handle, |_, window, _| window.refresh())
            .expect("window alive");
        self.cx.run_until_parked();
        let image = self
            .cx
            .capture_screenshot(handle)
            .expect("headless renderer");
        let mut painter = self.painter.borrow_mut();
        #[expect(
            clippy::cast_precision_loss,
            reason = "test windows are a few hundred pixels"
        )]
        let scale = image.width() as f32 / self.width;
        Shot {
            image,
            scale,
            report: painter.take_report(),
            stats: painter.stats(),
        }
    }

    /// Replaces what the window shows, as a rebuild would; the next frame paints it.
    pub(super) fn set_items(&mut self, items: Vec<DisplayItem>, resources: ResourceTable) {
        let list = Arc::new(DisplayList::new(items).expect("balanced list"));
        let resources = Arc::new(resources);
        let handle = self.any();
        self.cx
            .update_window(handle, |view, _, cx| {
                let root = view.downcast::<Root>().expect("the root view");
                root.update(cx, |root, cx| {
                    root.list = list;
                    root.resources = resources;
                    cx.notify();
                });
            })
            .expect("window alive");
    }

    /// Draws a frame without reading it back, and returns the painter's counters after it.
    pub(super) fn frame(&mut self) -> PaintStats {
        let handle = self.any();
        self.cx
            .update_window(handle, |_, window, _| window.refresh())
            .expect("window alive");
        self.cx.run_until_parked();
        self.painter.borrow().stats()
    }

    /// How many of `images` GPUI's sprite atlas holds.
    pub(super) fn in_atlas(&mut self, images: &[Arc<gpui::RenderImage>]) -> usize {
        let handle = self.any();
        self.cx
            .update_window(handle, |_, window, _| {
                images
                    .iter()
                    .filter(|image| window.has_image_atlas_entry(image))
                    .count()
            })
            .expect("window alive")
    }

    pub(super) fn set_scale(&mut self, scale: f32) {
        let handle = self.any();
        self.cx.simulate_window_scale_factor_change(handle, scale);
    }
}

pub(super) struct Shot {
    pub(super) image: RgbaImage,
    /// Device pixels per CSS pixel.
    pub(super) scale: f32,
    pub(super) report: Vec<Degraded>,
    pub(super) stats: PaintStats,
}

impl Shot {
    /// The pixel under a CSS point.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "test coordinates are small and positive"
    )]
    pub(super) fn at(&self, x: f32, y: f32) -> [u8; 4] {
        let px = (x * self.scale) as u32;
        let py = (y * self.scale) as u32;
        self.image.get_pixel(px, py).0
    }

    /// Pixels in a CSS rect that satisfy `test`.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "test coordinates are small and positive"
    )]
    pub(super) fn count(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        test: impl Fn(Rgba<u8>) -> bool,
    ) -> usize {
        let (x0, y0) = ((x * self.scale) as u32, (y * self.scale) as u32);
        let (x1, y1) = (((x + w) * self.scale) as u32, ((y + h) * self.scale) as u32);
        (y0..y1.min(self.image.height()))
            .flat_map(|py| (x0..x1.min(self.image.width())).map(move |px| (px, py)))
            .filter(|&(px, py)| test(*self.image.get_pixel(px, py)))
            .count()
    }
}

/// Channel-wise closeness, for colours that went through blending and rounding.
pub(super) fn near(pixel: [u8; 4], expected: [u8; 3], tolerance: u8) -> bool {
    pixel
        .iter()
        .zip(expected)
        .all(|(got, want)| got.abs_diff(want) <= tolerance)
}

/// True for pixels that are clearly not the white page.
pub(super) fn inked(pixel: Rgba<u8>) -> bool {
    pixel.0.iter().take(3).any(|c| *c < 200)
}

/// The platform's own text system, as the shipped app would shape with.
pub(super) fn text_system() -> Arc<dyn gpui::PlatformTextSystem> {
    #[cfg(target_os = "macos")]
    {
        Arc::new(gpui_apple::AppleTextSystem::new())
    }
    #[cfg(target_os = "linux")]
    {
        Arc::new(gpui_wgpu::CosmicTextSystem::new("IBM Plex Sans"))
    }
}
