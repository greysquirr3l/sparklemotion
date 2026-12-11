//! PERF-12: what the raster layer costs, for each shape of raster effect.
//!
//! The engine's work is measured by the benchmarks in `benches/`. This file measures the other
//! half: the CPU rasteriser, which is the layer that can miss the frame budget, because it
//! runs on the CPU and has to draw whatever changed.
//!
//! The measurement goes straight to the rasteriser, with a display list built by hand, so the
//! number is the rasteriser's own cost and not the window's paint. A raster effect is cached
//! as long as the thing it applies to does not move and its shape does not change, so the
//! number that matters is the one for an effect whose content changes every frame, because
//! that is the one that cannot be cached.
//!
//! The measurements are printed as well as asserted: the numbers move with the machine, so the
//! assertions are generous and the printed values are what `docs/performance.md` quotes.
#![cfg(all(
    any(target_os = "macos", target_os = "linux"),
    feature = "raster-effects"
))]

use std::time::Instant;

use ohmy::adapters::primary::paint::{RasterKey, RasterPort, RasterRequest};
use ohmy::adapters::secondary::raster::TinySkiaRasterizer;
use ohmy::domain::classifier::RasterReason;
use ohmy::domain::clip::{ClipShape, PopClipItem, PushClipItem};
use ohmy::domain::color::Rgba;
use ohmy::domain::display_list::DisplayList;
use ohmy::domain::fill::{Fill, FillItem};
use ohmy::domain::geometry::{Point, Px, Rect, RoundedRect, Scale, Size};
use ohmy::domain::ids::NodeId;
use ohmy::domain::item::DisplayItem;
use ohmy::domain::path::{Path, PathCommand};
use ohmy::domain::resources::ResourceTable;
use ohmy::domain::stacking::{
    BlendMode, Filter, Isolation, Opacity, PopStackingContextItem, PushStackingContextItem,
    Transform,
};

/// Inside a test module so the test-only allowances (`unwrap`, `expect`) cover the helpers too.
#[cfg(test)]
mod raster {
    use super::*;

    /// The node every item in the test belongs to.
    const N: NodeId = NodeId(1);

    /// The area the workloads cover, in CSS pixels: a panel of the size a dialog has.
    const BOUNDS: Rect = Rect {
        origin: Point {
            x: Px(0.0),
            y: Px(0.0),
        },
        size: Size {
            width: Px(600.0),
            height: Px(400.0),
        },
    };

    /// A solid fill over the whole area.
    fn fill() -> DisplayItem {
        DisplayItem::Fill(FillItem {
            node: N,
            shape: RoundedRect::square(BOUNDS),
            fill: Fill::Solid(Rgba::srgb(0.2, 0.4, 0.8, 1.0)),
        })
    }

    /// A hexagon covering the area, as a `clip-path: polygon()` does.
    fn hexagon() -> Path {
        let (w, h) = (600.0_f32, 400.0_f32);
        let points = [
            (w * 0.5, 0.0),
            (w, h * 0.25),
            (w, h * 0.75),
            (w * 0.5, h),
            (0.0, h * 0.75),
            (0.0, h * 0.25),
        ];
        let mut commands = vec![PathCommand::MoveTo(Point::new(
            Px(points[0].0),
            Px(points[0].1),
        ))];
        for (x, y) in &points[1..] {
            commands.push(PathCommand::LineTo(Point::new(Px(*x), Px(*y))));
        }
        commands.push(PathCommand::Close);
        Path { commands }
    }

    /// A stacking context over the area, with the filters given.
    fn context(filters: Vec<Filter>, backdrop_filters: Vec<Filter>) -> Vec<DisplayItem> {
        let mut item = PushStackingContextItem::plain(N, BOUNDS);
        item.opacity = Opacity::OPAQUE;
        item.transform = Transform::Identity;
        item.filters = filters;
        item.backdrop_filters = backdrop_filters;
        item.blend_mode = BlendMode::Normal;
        item.isolation = Isolation::Auto;
        vec![
            DisplayItem::PushStackingContext(item),
            fill(),
            DisplayItem::PopStackingContext(PopStackingContextItem { node: N }),
        ]
    }

    /// A stacking context with a backdrop filter, over the content it filters.
    ///
    /// The backdrop filter has to sit inside a backdrop root: a context that bounds what the
    /// filter reads, which the rasteriser finds by looking for an enclosing context that is not
    /// simply opaque. The root here is a group at 99% opacity, which is a backdrop root.
    fn backdrop_context() -> Vec<DisplayItem> {
        let mut root = PushStackingContextItem::plain(N, BOUNDS);
        root.opacity = Opacity::new(0.99);
        let mut inner = PushStackingContextItem::plain(N, BOUNDS);
        inner.backdrop_filters = vec![Filter::Blur(Px(16.0))];
        vec![
            DisplayItem::PushStackingContext(root),
            fill(),
            DisplayItem::PushStackingContext(inner),
            fill(),
            DisplayItem::PopStackingContext(PopStackingContextItem { node: N }),
            DisplayItem::PopStackingContext(PopStackingContextItem { node: N }),
        ]
    }

    /// How long the rasteriser takes for `items`, over `rounds` runs.
    fn measure(
        items: Vec<DisplayItem>,
        reason: RasterReason,
        scale: Scale,
        rounds: u32,
    ) -> std::time::Duration {
        let resources = ResourceTable::new();
        let list = DisplayList::new(items).expect("the list is well formed");
        let key = RasterKey::new(list.items(), &resources, BOUNDS.origin, scale, reason);
        let request = RasterRequest {
            items: &list,
            resources: &resources,
            reason,
            bounds: BOUNDS,
            scale,
            key,
        };
        let mut rasterizer = TinySkiaRasterizer::new();
        // The first run warms the caches inside the rasteriser.
        let first = rasterizer.rasterize(&request);
        assert!(first.is_some(), "the rasteriser draws this part");
        let started = Instant::now();
        for _ in 0..rounds {
            let output = rasterizer.rasterize(&request);
            assert!(output.is_some(), "the rasteriser draws this part");
        }
        started.elapsed() / rounds
    }

    /// The raster workloads, each with the part it rasterizes and why.
    fn workloads() -> Vec<(&'static str, Vec<DisplayItem>, RasterReason)> {
        let clipped = vec![
            DisplayItem::PushClip(PushClipItem {
                node: N,
                shape: ClipShape::Path(hexagon()),
            }),
            fill(),
            DisplayItem::PopClip(PopClipItem { node: N }),
        ];
        vec![
            ("a plain fill", vec![fill()], RasterReason::Filter),
            ("a clipped hexagon", clipped, RasterReason::PathClip),
            (
                "a blurred group",
                context(vec![Filter::Blur(Px(16.0))], Vec::new()),
                RasterReason::Filter,
            ),
            (
                "a blurred backdrop",
                backdrop_context(),
                RasterReason::BackdropFilter,
            ),
        ]
    }

    /// Reports what each raster workload costs, and fails if one of them misses the frame budget
    /// by a wide margin.
    #[test]
    fn the_raster_workloads_report_what_they_cost() {
        /// The frame budget at 120 fps.
        const BUDGET: std::time::Duration = std::time::Duration::from_micros(8_333);

        // 1x, and 2x as on a Retina display, where a raster has four times the pixels.
        let scales = [(1, Scale::IDENTITY), (2, Scale::new(2.0).expect("a scale"))];
        for ((name, items, reason), (factor, scale)) in workloads()
            .into_iter()
            .flat_map(|w| scales.map(|s| (w.clone(), s)))
        {
            let rounds = 20;
            let cost = measure(items, reason, scale, rounds);
            let verdict = if cost <= BUDGET {
                "within the 8.33 ms budget"
            } else {
                "over the 8.33 ms budget"
            };
            // The profile is part of the reading: a debug build runs the convolution about a
            // hundred times slower, so only a release build says what a frame costs.
            let profile = if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            };
            println!("{name:>18} at {factor}x: {cost:?} a raster, {verdict} ({profile})");
            assert!(
                cost < runaway_bound(),
                "{name} cost {cost:?} to raster, past the runaway bound"
            );
        }
    }

    /// The bound a raster may not pass.
    ///
    /// This is a runaway guard, not the frame budget: what it catches is a raster that costs
    /// something absurd, not one that costs a frame. A debug build runs the convolution about
    /// a hundred times slower than a release build, so the bound scales with the profile.
    const fn runaway_bound() -> std::time::Duration {
        if cfg!(debug_assertions) {
            std::time::Duration::from_secs(5)
        } else {
            std::time::Duration::from_millis(83)
        }
    }
}
