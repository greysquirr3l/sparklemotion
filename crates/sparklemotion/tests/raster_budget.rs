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

use sparklemotion::adapters::primary::paint::{RasterKey, RasterPort, RasterRequest};
use sparklemotion::adapters::secondary::raster::TinySkiaRasterizer;
use sparklemotion::domain::classifier::RasterReason;
use sparklemotion::domain::display_list::DisplayList;
use sparklemotion::domain::geometry::Scale;
use sparklemotion::domain::item::DisplayItem;
use sparklemotion::domain::resources::ResourceTable;

#[path = "support/raster_workloads.rs"]
pub mod raster_workloads;
use raster_workloads::{BOUNDS, workloads};

/// Inside a test module so the test-only allowances (`unwrap`, `expect`) cover the helpers too.
#[cfg(test)]
mod raster {
    use super::*;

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
