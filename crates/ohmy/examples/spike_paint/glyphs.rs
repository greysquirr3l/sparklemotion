//! Text from glyph ids shaped outside GPUI.
//!
//! The font bytes are registered with `TextSystem::add_fonts` and also
//! shaped with harfrust, the shaper Parley uses. The resulting glyph ids and
//! pen positions are painted with `Window::paint_glyph`. `GlyphId` and
//! `FontId` are public tuple structs, so they can be built from any number.
//! Whether the number means the same glyph to the platform text system is
//! what [`compare_with_gpui`] checks.

use gpui::{FontId, GlyphId, Hsla, Pixels, Point, SharedString, TextRun, Window, font, point, px};
use harfrust::{ShapeOptions, ShaperData, UnicodeBuffer};
use read_fonts::{FontRef, TableProvider};

use super::error::SpikeError;

/// Inter Regular, SIL OFL 1.1. See `examples/assets/Inter-LICENSE`.
pub(super) const INTER: &[u8] = include_bytes!("../assets/Inter-Regular.ttf");

/// The family name the font registers under.
pub(super) const FAMILY: &str = "Inter";

/// A shaped run: ids and pen positions relative to the run origin.
#[derive(Clone, Debug)]
pub(super) struct GlyphRun {
    text: String,
    size: Pixels,
    glyphs: Vec<(GlyphId, Pixels)>,
}

impl GlyphRun {
    /// Shapes `text` at `size` with harfrust. Advances come from the font
    /// units per em, so no hinting or rounding is applied.
    pub(super) fn shape(text: &str, size: Pixels) -> Result<Self, SpikeError> {
        let font = FontRef::new(INTER).map_err(|e| SpikeError(format!("parse font: {e}")))?;
        let units_per_em = font
            .head()
            .map_err(|e| SpikeError(format!("head table: {e}")))?
            .units_per_em();
        let scale = f32::from(size) / f32::from(units_per_em);
        let data = ShaperData::new(&font);
        let shaper = data.shaper(&font).build();
        let mut buffer = UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        let output = shaper.shape(buffer, ShapeOptions::new());
        let mut pen = 0.0_f32;
        let mut glyphs = Vec::new();
        for (info, position) in output.glyph_infos().iter().zip(output.glyph_positions()) {
            let x = pen + position.x_offset as f32 * scale;
            glyphs.push((GlyphId(info.glyph_id), px(x)));
            pen += position.x_advance as f32 * scale;
        }
        Ok(Self {
            text: text.to_owned(),
            size,
            glyphs,
        })
    }

    /// Paints every glyph with its baseline at `origin.y`.
    pub(super) fn paint(
        &self,
        window: &mut Window,
        font_id: FontId,
        origin: Point<Pixels>,
        color: Hsla,
    ) -> gpui::Result<()> {
        for &(glyph, x) in &self.glyphs {
            window.paint_glyph(
                point(origin.x + x, origin.y),
                font_id,
                glyph,
                self.size,
                color,
            )?;
        }
        Ok(())
    }

    pub(super) fn text(&self) -> &str {
        &self.text
    }

    pub(super) fn ids(&self) -> Vec<u32> {
        self.glyphs.iter().map(|(id, _)| id.0).collect()
    }
}

/// Result of asking GPUI to shape the same text with the same font.
#[derive(Debug)]
pub(super) struct Comparison {
    pub(super) resolved_font: FontId,
    pub(super) gpui_font_matches_run: bool,
    pub(super) external_ids: Vec<u32>,
    pub(super) gpui_ids: Vec<u32>,
    pub(super) max_position_delta: f32,
}

impl Comparison {
    pub(super) fn ids_agree(&self) -> bool {
        self.external_ids == self.gpui_ids
    }
}

/// Shapes `run.text()` with GPUI's own text system and compares glyph ids
/// and pen positions against the external shaping.
pub(super) fn compare_with_gpui(window: &Window, run: &GlyphRun) -> Comparison {
    let system = window.text_system();
    let resolved = system.resolve_font(&font(FAMILY));
    let text = SharedString::from(run.text().to_owned());
    let runs = [TextRun {
        len: text.len(),
        font: font(FAMILY),
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }];
    let line = system.shape_line(text, run.size, &runs, None);
    let mut gpui_ids = Vec::new();
    let mut max_delta = 0.0_f32;
    let mut same_font = true;
    for shaped_run in &line.runs {
        same_font &= shaped_run.font_id == resolved;
        for (glyph, ours) in shaped_run.glyphs.iter().zip(&run.glyphs) {
            max_delta = max_delta.max((f32::from(glyph.position.x) - f32::from(ours.1)).abs());
        }
        gpui_ids.extend(shaped_run.glyphs.iter().map(|g| g.id.0));
    }
    Comparison {
        resolved_font: resolved,
        gpui_font_matches_run: same_font,
        external_ids: run.ids(),
        gpui_ids,
        max_position_delta: max_delta,
    }
}
