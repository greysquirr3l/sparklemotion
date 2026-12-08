//! What a frame cost, split by the layer that paid it.
//!
//! A frame goes through four layers: the engine resolves style and layout, the display list is
//! built from the resolved document, the paint backend issues GPUI's own primitives, and the
//! CPU rasteriser draws what GPUI has no primitive for. Each layer is timed on its own, so a
//! profile says which one to work on instead of only that the frame was slow.
//!
//! The timings are measured by the adapters that do the work and are pure values here: the
//! domain holds no clock.

use std::time::Duration;

/// The time one layer spent, and the layers of a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LayerCost {
    /// Style and layout: the cascade, then the layout of the tree.
    pub resolve: Duration,
    /// Turning the resolved document into a display list.
    pub build: Duration,
    /// Issuing GPUI's own paint primitives.
    pub native_paint: Duration,
    /// Drawing what GPUI cannot draw, on the CPU.
    pub raster: Duration,
}

impl LayerCost {
    /// The time all four layers spent.
    #[must_use]
    pub fn total(&self) -> Duration {
        self.resolve + self.build + self.native_paint + self.raster
    }

    /// The cost of another frame, added to this one.
    #[must_use]
    pub fn added(&self, other: &Self) -> Self {
        Self {
            resolve: self.resolve + other.resolve,
            build: self.build + other.build,
            native_paint: self.native_paint + other.native_paint,
            raster: self.raster + other.raster,
        }
    }

    /// What this frame cost over `earlier`: the time between the two readings.
    ///
    /// The layers are counted, not measured, so a reading taken between the two layers of a
    /// frame leaves the layer it missed out of the difference.
    #[must_use]
    pub const fn since(&self, earlier: &Self) -> Self {
        Self {
            resolve: self.resolve.saturating_sub(earlier.resolve),
            build: self.build.saturating_sub(earlier.build),
            native_paint: self.native_paint.saturating_sub(earlier.native_paint),
            raster: self.raster.saturating_sub(earlier.raster),
        }
    }

    /// The time the layers spent, other than the CPU rasteriser.
    #[must_use]
    pub fn without_raster(&self) -> Duration {
        self.resolve + self.build + self.native_paint
    }

    /// The frame budget at `fps` frames per second.
    #[must_use]
    pub fn budget(fps: u32) -> Duration {
        Duration::from_secs(1) / fps.max(1)
    }

    /// True when the frame took longer than `budget`.
    #[must_use]
    pub fn misses(&self, budget: Duration) -> bool {
        self.total() > budget
    }

    /// The layers that took longer than `budget` on their own.
    ///
    /// A frame can miss the budget without any one layer missing it, so this names the layers
    /// to look at, and the caller decides what to do about a frame that misses it as a whole.
    #[must_use]
    pub fn layers_over(&self, budget: Duration) -> Vec<&'static str> {
        let mut over = Vec::new();
        if self.resolve > budget {
            over.push("resolve");
        }
        if self.build > budget {
            over.push("build");
        }
        if self.native_paint > budget {
            over.push("native_paint");
        }
        if self.raster > budget {
            over.push("raster");
        }
        over
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_total_is_the_sum_of_the_layers() {
        let cost = LayerCost {
            resolve: Duration::from_millis(1),
            build: Duration::from_millis(2),
            native_paint: Duration::from_millis(3),
            raster: Duration::from_millis(4),
        };
        assert_eq!(cost.total(), Duration::from_millis(10));
        assert_eq!(cost.without_raster(), Duration::from_millis(6));
    }

    #[test]
    fn the_budget_at_one_hundred_and_twenty_fps_is_eight_and_a_bit_milliseconds() {
        let budget = LayerCost::budget(120);
        assert_eq!(budget, Duration::from_nanos(8_333_333));
    }

    #[test]
    fn a_layer_over_the_budget_is_named() {
        let cost = LayerCost {
            resolve: Duration::from_millis(2),
            build: Duration::from_millis(1),
            native_paint: Duration::from_millis(1),
            raster: Duration::from_millis(9),
        };
        assert_eq!(cost.layers_over(Duration::from_millis(8)), ["raster"]);
        assert!(cost.misses(Duration::from_millis(8)));
    }

    #[test]
    fn a_frame_that_misses_the_budget_without_one_layer_missing_it_names_no_layer() {
        let cost = LayerCost {
            resolve: Duration::from_millis(3),
            build: Duration::from_millis(3),
            native_paint: Duration::from_millis(3),
            raster: Duration::from_millis(0),
        };
        assert!(cost.misses(Duration::from_millis(8)));
        assert_eq!(
            cost.layers_over(Duration::from_millis(8)),
            Vec::<&str>::new()
        );
    }
}
