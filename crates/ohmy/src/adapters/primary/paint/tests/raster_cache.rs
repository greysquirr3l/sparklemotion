//! The raster cache seen through a real window: what is rasterised again, and what GPUI's atlas
//! holds while content animates.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use super::harness::{Scene, near};
use crate::adapters::primary::paint::rasters::Budget;
use crate::adapters::primary::paint::{Painter, RasterOutput, RasterPort, RasterRequest};
use crate::domain::clip::{ClipShape, PopClipItem, PushClipItem};
use crate::domain::color::Rgba;
use crate::domain::fill::{Fill, FillItem};
use crate::domain::geometry::{CornerRadii, Point, Px, Rect, RoundedRect};
use crate::domain::ids::{NodeId, ResourceId};
use crate::domain::image::{ImageFit, ImageItem};
use crate::domain::item::DisplayItem;
use crate::domain::path::{Path, PathCommand};
use crate::domain::resources::{ImageData, Resource, ResourceTable};
use crate::domain::stacking::{Filter, PopStackingContextItem, PushStackingContextItem, Transform};
use crate::domain::transform::Affine2;

const N: NodeId = NodeId(3);

/// Paints every request solid green at its size in device pixels, and counts the requests.
struct Solid {
    asked: Rc<Cell<usize>>,
}

impl RasterPort for Solid {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "test rasters are a few hundred pixels"
    )]
    fn rasterize(&mut self, request: &RasterRequest<'_>) -> Option<RasterOutput> {
        self.asked.set(self.asked.get() + 1);
        let scale = request.scale.get();
        let side = |css: f32| ((css * scale).ceil() as u32).max(1);
        let (w, h) = (
            side(request.bounds.size.width.get()),
            side(request.bounds.size.height.get()),
        );
        let pixels = [0_u8, 255, 0, 255].repeat((w * h) as usize);
        Some(RasterOutput {
            image: ImageData::rgba8(w, h, pixels.into()).ok()?,
            rect: request.bounds,
        })
    }
}

fn solid_port() -> (Box<dyn RasterPort>, Rc<Cell<usize>>) {
    let asked = Rc::new(Cell::new(0));
    let port = Solid {
        asked: Rc::clone(&asked),
    };
    (Box::new(port), asked)
}

fn hexagon(cx: f32, cy: f32, r: f32) -> Path {
    let corner = |k: u8| {
        let angle = f32::from(k).mul_add(60.0, 30.0).to_radians();
        Point::new(
            Px(r.mul_add(angle.cos(), cx)),
            Px(r.mul_add(angle.sin(), cy)),
        )
    };
    let mut commands = vec![PathCommand::MoveTo(corner(0))];
    commands.extend((1..6).map(|k| PathCommand::LineTo(corner(k))));
    commands.push(PathCommand::Close);
    Path { commands }
}

/// A `clip-path: polygon()` hexagon filled with `color`, centred on (`cx`, `cy`).
fn cell(cx: f32, cy: f32, color: Rgba) -> Vec<DisplayItem> {
    let r = 12.0;
    vec![
        DisplayItem::PushClip(PushClipItem {
            node: N,
            shape: ClipShape::Path(hexagon(cx, cy, r)),
            scroll: None,
        }),
        DisplayItem::Fill(FillItem {
            node: N,
            shape: RoundedRect::square(Rect::from_xywh(cx - r, cy - r, 2.0 * r, 2.0 * r)),
            fill: Fill::Solid(color),
        }),
        DisplayItem::PopClip(PopClipItem { node: N }),
    ]
}

const COLUMNS: u8 = 13;
const PITCH: f32 = 26.0;

fn centre(index: u8) -> (f32, f32) {
    let (column, row) = (index % COLUMNS, index / COLUMNS);
    (
        f32::from(column).mul_add(PITCH, PITCH / 2.0),
        f32::from(row).mul_add(PITCH, PITCH / 2.0),
    )
}

/// The periodic table: 118 hexagons, each its own colour, and `hovered` scaled up about its
/// centre the way a `:hover { transform: scale(1.2) }` rule does.
fn table(hovered: Option<u8>) -> Vec<DisplayItem> {
    (0..118_u8)
        .flat_map(|index| {
            let (cx, cy) = centre(index);
            let shade = f32::from(index) / 117.0;
            let hexagon = cell(cx, cy, Rgba::srgb(shade, 0.5, 1.0 - shade, 1.0));
            if hovered != Some(index) {
                return hexagon;
            }
            let mut context = PushStackingContextItem::plain(
                N,
                Rect::from_xywh(cx - 12.0, cy - 12.0, 24.0, 24.0),
            );
            context.transform = Transform::Affine(Affine2 {
                a: 1.2,
                d: 1.2,
                e: -0.2 * cx,
                f: -0.2 * cy,
                ..Affine2::IDENTITY
            });
            let mut scaled = vec![DisplayItem::PushStackingContext(context)];
            scaled.extend(hexagon);
            scaled.push(DisplayItem::PopStackingContext(PopStackingContextItem {
                node: N,
            }));
            scaled
        })
        .collect()
}

#[test]
fn raster_hovering_one_of_118_clipped_cells_rasterises_only_that_cell() {
    let (port, asked) = solid_port();
    let width = f32::from(COLUMNS) * PITCH;
    let mut scene = Scene::with_painter(
        table(None),
        ResourceTable::new(),
        Painter::with_raster(port),
        width,
        10.0 * PITCH,
    );
    let first = scene.frame();
    assert_eq!(asked.get(), 118, "every cell once");
    assert_eq!(first.raster_images, 118);
    assert_eq!(first.cached_rasters, 118);

    scene.set_items(table(Some(40)), ResourceTable::new());
    let hovered = scene.shot();
    assert_eq!(
        asked.get(),
        119,
        "only the hovered cell was rasterised again"
    );
    let (cx, cy) = centre(40);
    assert!(
        near(hovered.at(cx, cy), [0, 255, 0], 2),
        "and it is painted"
    );

    scene.set_items(table(None), ResourceTable::new());
    let back = scene.frame();
    assert_eq!(asked.get(), 119, "leaving the cell reuses its old raster");
    assert_eq!(back.raster_images, 119);
    assert!(back.raster_hits >= 117 + 118, "hits: {}", back.raster_hits);
    assert_eq!(back.release_failures, 0);
}

#[test]
fn raster_content_that_only_moved_is_not_rasterised_again() {
    let (port, asked) = solid_port();
    let mut scene = Scene::with_painter(
        cell(20.0, 20.0, Rgba::BLACK),
        ResourceTable::new(),
        Painter::with_raster(port),
        100.0,
        40.0,
    );
    scene.frame();
    // A fractional position: GPUI snaps the image to device pixels when it paints it.
    scene.set_items(cell(70.25, 20.0, Rgba::BLACK), ResourceTable::new());
    let moved = scene.shot();
    assert_eq!(asked.get(), 1);
    assert_eq!(moved.stats.raster_images, 1);
    assert!(
        near(moved.at(70.0, 20.0), [0, 255, 0], 2),
        "drawn where it is now"
    );
    assert!(
        near(moved.at(20.0, 20.0), [255, 255, 255], 2),
        "not where it was"
    );
}

/// Ids are per table: id 0 in the next build can be other bytes. The cache must see that.
#[test]
fn raster_a_resource_id_that_names_new_bytes_is_rasterised_again() {
    let pixels = |value: u8| -> Arc<[u8]> { vec![value, value, value, 255].into() };
    let table = |bytes: &Arc<[u8]>| {
        let mut table = ResourceTable::new();
        let data = ImageData::rgba8(1, 1, Arc::clone(bytes)).expect("one pixel");
        table.insert(Resource::Image(data));
        table
    };
    let mut context = PushStackingContextItem::plain(N, Rect::from_xywh(0.0, 0.0, 16.0, 16.0));
    context.filters = vec![Filter::Grayscale(1.0)];
    let items = vec![
        DisplayItem::PushStackingContext(context),
        DisplayItem::Image(ImageItem {
            node: N,
            resource: ResourceId(0),
            rect: Rect::from_xywh(0.0, 0.0, 16.0, 16.0),
            fit: ImageFit::Fill,
            radii: CornerRadii::ZERO,
        }),
        DisplayItem::PopStackingContext(PopStackingContextItem { node: N }),
    ];
    let (port, asked) = solid_port();
    let dark = pixels(10);
    let mut scene = Scene::with_painter(
        items.clone(),
        table(&dark),
        Painter::with_raster(port),
        16.0,
        16.0,
    );
    scene.frame();
    assert_eq!(asked.get(), 1);

    scene.set_items(items.clone(), table(&dark));
    scene.frame();
    assert_eq!(
        asked.get(),
        1,
        "a rebuild that keeps the bytes keeps the raster"
    );

    let light = pixels(240);
    scene.set_items(items, table(&light));
    scene.frame();
    assert_eq!(
        asked.get(),
        2,
        "the same id naming other bytes is rasterised again"
    );
}

fn blurred(sigma: f32) -> Vec<DisplayItem> {
    let mut context = PushStackingContextItem::plain(N, Rect::from_xywh(20.0, 20.0, 40.0, 40.0));
    context.filters = vec![Filter::Blur(Px(sigma))];
    vec![
        DisplayItem::PushStackingContext(context),
        DisplayItem::Fill(FillItem {
            node: N,
            shape: RoundedRect::square(Rect::from_xywh(20.0, 20.0, 40.0, 40.0)),
            fill: Fill::Solid(Rgba::BLACK),
        }),
        DisplayItem::PopStackingContext(PopStackingContextItem { node: N }),
    ]
}

/// Ten seconds of a blur radius animating at 60 Hz: a new raster every frame. The cache and the
/// atlas stay within the budget, every retired image leaves the atlas, and the element never
/// disappears from a frame (an image dropped while a frame still used it would).
#[test]
fn raster_an_animated_blur_keeps_the_cache_and_the_atlas_bounded() {
    let budget = Budget {
        entries: 8,
        bytes: 1 << 20,
    };
    let (port, asked) = solid_port();
    let mut scene = Scene::with_painter(
        blurred(1.0),
        ResourceTable::new(),
        Painter::with_raster_budget(port, budget),
        80.0,
        80.0,
    );
    let tick = Duration::from_micros(16_667);
    let mut elapsed = Duration::ZERO;
    let mut made: HashMap<usize, Arc<gpui::RenderImage>> = HashMap::new();
    let mut frame: u16 = 0;
    while elapsed < Duration::from_secs(10) {
        frame += 1;
        scene.cx.advance_clock(tick);
        elapsed += tick;
        scene.set_items(
            blurred(f32::from(frame).mul_add(0.01, 1.0)),
            ResourceTable::new(),
        );
        let stats = if frame.is_multiple_of(60) {
            let shot = scene.shot();
            assert!(
                near(shot.at(40.0, 40.0), [0, 255, 0], 2),
                "frame {frame}: the element is on screen"
            );
            shot.stats
        } else {
            scene.frame()
        };
        assert!(stats.cached_rasters <= budget.entries, "frame {frame}");
        assert!(stats.cached_raster_bytes <= budget.bytes, "frame {frame}");
        for image in scene.painter.borrow().raster_images() {
            made.insert(Arc::as_ptr(&image).addr(), image);
        }
    }
    assert!(
        asked.get() >= 600,
        "a new raster every frame: {}",
        asked.get()
    );
    let all: Vec<_> = made.into_values().collect();
    assert!(all.len() >= 600);
    // One more frame of the same content hands back what the last frame evicted.
    let last = scene.frame();
    assert_eq!(last.release_failures, 0);
    let held = scene.in_atlas(&all);
    assert!(
        held <= budget.entries,
        "the atlas holds {held} of {} rasters made",
        all.len()
    );
}
