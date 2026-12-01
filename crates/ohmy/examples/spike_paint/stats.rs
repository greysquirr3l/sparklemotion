//! Frame timing for the spike.
//!
//! `paint` is the wall time spent inside the custom element's paint, which
//! includes building the CPU image and the atlas upload that `paint_image`
//! performs. `interval` is the time between two paint starts, so it follows
//! the display link. GPU execution time is not measured here.

use std::time::{Duration, Instant};

/// Samples collected across one run.
#[derive(Debug, Default)]
pub(super) struct FrameStats {
    paint: Vec<Duration>,
    interval: Vec<Duration>,
    previous_start: Option<Instant>,
    first_start: Option<Instant>,
    per_second: Vec<u32>,
    /// `RenderImage`s created by the raster layer.
    pub(super) images_created: u64,
    /// `RenderImage`s handed to `Window::drop_image`.
    pub(super) images_dropped: u64,
    /// Bytes of pixel data produced for the raster layer or the surface.
    pub(super) bytes_produced: u64,
}

impl FrameStats {
    /// Marks the start of a paint and returns the instant to pass to [`Self::end_frame`].
    pub(super) fn begin_frame(&mut self) -> Instant {
        let now = Instant::now();
        let first = *self.first_start.get_or_insert(now);
        let bucket = now.duration_since(first).as_secs() as usize;
        if self.per_second.len() <= bucket {
            self.per_second.resize(bucket + 1, 0);
        }
        if let Some(count) = self.per_second.get_mut(bucket) {
            *count += 1;
        }
        if let Some(previous) = self.previous_start.replace(now) {
            self.interval.push(now.duration_since(previous));
        }
        now
    }

    /// Records how long the paint that started at `start` took.
    pub(super) fn end_frame(&mut self, start: Instant) {
        self.paint.push(start.elapsed());
    }

    /// Number of completed paints.
    pub(super) const fn frames(&self) -> usize {
        self.paint.len()
    }

    /// Formats the summary printed at the end of a run.
    pub(super) fn report(&self, label: &str, scale_factor: f32, wall: Duration) -> String {
        let paint = Summary::of(&self.paint);
        let interval = Summary::of(&self.interval);
        format!(
            "[{label}] scale_factor={scale_factor} wall={wall_s:.1}s frames={frames}\n\
             [{label}] paint_ms   p50={p50:.3} p95={p95:.3} p99={p99:.3} max={max:.3} mean={mean:.3}\n\
             [{label}] interval_ms p50={ip50:.3} p95={ip95:.3} max={imax:.3} mean={imean:.3}\n\
             [{label}] frames_per_second={per_second:?}\n             [{label}] images_created={created} images_dropped={dropped} bytes_produced={bytes}",
            wall_s = wall.as_secs_f64(),
            frames = self.frames(),
            p50 = paint.p50,
            p95 = paint.p95,
            p99 = paint.p99,
            max = paint.max,
            mean = paint.mean,
            ip50 = interval.p50,
            ip95 = interval.p95,
            imax = interval.max,
            imean = interval.mean,
            per_second = self.per_second,
            created = self.images_created,
            dropped = self.images_dropped,
            bytes = self.bytes_produced,
        )
    }
}

/// Percentiles in milliseconds.
struct Summary {
    p50: f64,
    p95: f64,
    p99: f64,
    max: f64,
    mean: f64,
}

impl Summary {
    fn of(samples: &[Duration]) -> Self {
        let mut millis: Vec<f64> = samples.iter().map(|d| d.as_secs_f64() * 1000.0).collect();
        millis.sort_by(f64::total_cmp);
        let at = |fraction: f64| -> f64 {
            if millis.is_empty() {
                return 0.0;
            }
            let last = millis.len().saturating_sub(1);
            let index = (last as f64 * fraction).round() as usize;
            millis.get(index.min(last)).copied().unwrap_or(0.0)
        };
        let mean = if millis.is_empty() {
            0.0
        } else {
            millis.iter().sum::<f64>() / millis.len() as f64
        };
        Self {
            p50: at(0.50),
            p95: at(0.95),
            p99: at(0.99),
            max: at(1.0),
            mean,
        }
    }
}
