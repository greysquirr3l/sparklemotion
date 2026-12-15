//! State shared between the root view and the paint element.

use std::collections::BTreeSet;
use std::time::Instant;

use super::config::Config;
use super::glyphs::TextAssets;
use super::raster::RasterLayer;
use super::stats::FrameStats;
use super::surface::SurfaceLayer;

/// Everything the element needs across frames. The element itself is rebuilt
/// on every render, so nothing that must survive lives on it.
#[derive(Debug)]
pub(super) struct Session {
    pub(super) config: Config,
    pub(super) stats: FrameStats,
    pub(super) raster: RasterLayer,
    pub(super) surface: Option<SurfaceLayer>,
    /// `None` when the font file is missing: the glyph cells are skipped.
    pub(super) text: Option<TextAssets>,
    pub(super) started: Option<Instant>,
    pub(super) glyph_check_done: bool,
    pub(super) scale_factor: f32,
    reported: bool,
    errors: BTreeSet<String>,
}

impl Session {
    pub(super) fn new(
        config: Config,
        raster: RasterLayer,
        surface: Option<SurfaceLayer>,
        text: Option<TextAssets>,
    ) -> Self {
        Self {
            config,
            stats: FrameStats::default(),
            raster,
            surface,
            text,
            started: None,
            glyph_check_done: false,
            scale_factor: 1.0,
            reported: false,
            errors: BTreeSet::new(),
        }
    }

    /// Keeps the first occurrence of each distinct paint error for the report.
    pub(super) fn note(&mut self, what: &str, result: gpui::Result<()>) {
        if let Err(error) = result {
            self.errors.insert(format!("{what}: {error}"));
        }
    }

    /// Prints the end-of-run report once. Returns false if it was already printed.
    pub(super) fn print_report(&mut self) -> bool {
        if self.reported {
            return false;
        }
        self.reported = true;
        let wall = self.started.map_or_else(Default::default, |s| s.elapsed());
        let label = self.config.mode.label();
        println!("{}", self.stats.report(label, self.scale_factor, wall));
        for error in &self.errors {
            println!("[{label}] paint error: {error}");
        }
        true
    }
}
