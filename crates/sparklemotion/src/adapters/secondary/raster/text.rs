//! Glyph runs as paths, from the outlines in the font.
//!
//! A run becomes one path for its glyphs plus one per decoration, in document space, so a
//! shadow is the same paths drawn moved. Synthetic italic skews the outlines and synthetic bold
//! strokes them as well as filling them, the way Skia (and so Chrome) fakes both.

use skrifa::instance::Size;
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::{FontRef, GlyphId as SkrifaGlyphId, MetadataProvider, Tag};
use tiny_skia::{LineCap, Path as SkPath, PathBuilder, Stroke, StrokeDash};

use crate::domain::color::Rgba;
use crate::domain::resources::{FontData, ResourceTable};
use crate::domain::text::{DecorationLine, DecorationStyle, GlyphRunItem, TextDecoration};

/// A run ready to draw.
pub(super) struct RunPaths {
    /// Every glyph's outline; `None` when the run is only spaces.
    pub(super) glyphs: Option<SkPath>,
    /// For synthetic bold, the width of the stroke drawn over the fill.
    pub(super) bold: Option<f32>,
    /// Underlines and overlines, drawn under the glyphs.
    pub(super) under: Vec<Decoration>,
    /// Line-throughs, drawn over the glyphs.
    pub(super) through: Vec<Decoration>,
}

/// One decoration line.
pub(super) struct Decoration {
    pub(super) path: SkPath,
    pub(super) color: Rgba,
    /// `None` fills the path; otherwise it is stroked.
    pub(super) stroke: Option<Stroke>,
}

/// The run's paths. `None` when its font is missing, does not parse, or is a colour font,
/// whose glyphs are pictures rather than outlines.
pub(super) fn paths(run: &GlyphRunItem, resources: &ResourceTable) -> Option<RunPaths> {
    let font = resources.font(run.font)?;
    if font.is_color {
        return None;
    }
    let glyphs = match glyph_path(run, font)? {
        Outlines::Drawn(path) => Some(path),
        Outlines::Blank => None,
    };
    let (under, through) = run
        .decorations
        .iter()
        .filter_map(|d| decoration(run, d))
        .partition(|(line, _)| *line != DecorationLine::LineThrough);
    let strip =
        |list: Vec<(DecorationLine, Decoration)>| list.into_iter().map(|(_, d)| d).collect();
    Some(RunPaths {
        glyphs,
        bold: run.synthesis.embolden.then(|| bold_width(run.size.get())),
        under: strip(under),
        through: strip(through),
    })
}

/// Skia's fake bold: a stroke of 1/24 of the size at 9px and below, easing to 1/32 at 36px
/// and above.
fn bold_width(size: f32) -> f32 {
    let t = ((size - 9.0) / 27.0).clamp(0.0, 1.0);
    let ratio = (1.0 / 32.0 - 1.0 / 24.0f32).mul_add(t, 1.0 / 24.0);
    size * ratio
}

/// The outlines of a run's glyphs.
enum Outlines {
    /// The glyphs' path.
    Drawn(SkPath),
    /// Nothing to draw: the run is only spaces.
    Blank,
}

/// `None` when the face does not parse, has no outlines, or a glyph cannot be drawn, so the part
/// is refused rather than drawn without its text.
///
/// skrifa, not ttf-parser: ttf-parser 0.25 finds no outlines in macOS's San Francisco
/// (`SFNS.ttf`, the `system-ui` face) and reports them as empty glyphs, which drew every
/// `system-ui` run in a rasterised part as blank space.
fn glyph_path(run: &GlyphRunItem, font: &FontData) -> Option<Outlines> {
    let face = FontRef::from_index(font.bytes(), font.face_index).ok()?;
    let em = f32::from(face.head().ok()?.units_per_em());
    if em <= 0.0 {
        return None;
    }
    // Settings for axes the face does not have are ignored, as a shaper ignores them.
    let location = face
        .axes()
        .location(run.variations.iter().map(|v| (Tag::new(&v.tag.0), v.value)));
    let outlines = face.outline_glyphs();
    let skew = run
        .synthesis
        .skew_degrees
        .map_or(0.0, |degrees| degrees.to_radians().tan());
    let mut builder = PathBuilder::new();
    for glyph in &run.glyphs {
        let mut pen = Pen {
            builder: &mut builder,
            x: run.origin.x.get() + glyph.x.get(),
            y: run.origin.y.get() + glyph.y.get(),
            scale: run.size.get() / em,
            skew,
        };
        // A space has an empty outline and draws nothing; an id the face cannot draw refuses.
        let outline = outlines.get(SkrifaGlyphId::new(glyph.id.0))?;
        outline
            .draw(
                DrawSettings::unhinted(Size::unscaled(), &location),
                &mut pen,
            )
            .ok()?;
    }
    Some(builder.finish().map_or(Outlines::Blank, Outlines::Drawn))
}

/// Maps font units (y up, origin on the baseline) to document pixels (y down).
struct Pen<'a> {
    builder: &'a mut PathBuilder,
    x: f32,
    y: f32,
    scale: f32,
    /// Horizontal lean per unit of height, for synthetic italic.
    skew: f32,
}

impl Pen<'_> {
    fn at(&self, fx: f32, fy: f32) -> (f32, f32) {
        let x = self.skew.mul_add(fy, fx).mul_add(self.scale, self.x);
        let y = fy.mul_add(-self.scale, self.y);
        (x, y)
    }
}

impl OutlinePen for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.builder.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.builder.line_to(x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (x1, y1) = self.at(x1, y1);
        let (x, y) = self.at(x, y);
        self.builder.quad_to(x1, y1, x, y);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (x1, y1) = self.at(x1, y1);
        let (x2, y2) = self.at(x2, y2);
        let (x, y) = self.at(x, y);
        self.builder.cubic_to(x1, y1, x2, y2, x, y);
    }

    fn close(&mut self) {
        self.builder.close();
    }
}

/// A decoration as the painter draws it natively, so both backends agree: bars for solid and
/// double, a stroked line for dashed and dotted, quadratic half-waves for wavy.
fn decoration(run: &GlyphRunItem, d: &TextDecoration) -> Option<(DecorationLine, Decoration)> {
    let thickness = d.thickness.get().max(0.0);
    let length = d.length.get();
    if !(thickness > 0.0 && length > 0.0) {
        return None;
    }
    let left = run.origin.x.get() + d.start.get();
    let top = run.origin.y.get() + d.offset.get();
    let right = left + length;
    let bar = |b: &mut PathBuilder, top: f32| {
        if let Some(rect) = tiny_skia::Rect::from_xywh(left, top, length, thickness) {
            b.push_rect(rect);
        }
    };
    let mut b = PathBuilder::new();
    let middle = top + thickness / 2.0;
    let stroke = match d.style {
        DecorationStyle::Solid => {
            bar(&mut b, top);
            None
        }
        DecorationStyle::Double => {
            bar(&mut b, top);
            bar(&mut b, thickness.mul_add(2.0, top));
            None
        }
        DecorationStyle::Dashed | DecorationStyle::Dotted | DecorationStyle::Wavy => {
            b.move_to(left, middle);
            let dash = match d.style {
                DecorationStyle::Dashed => StrokeDash::new(vec![thickness * 3.0; 2], 0.0),
                DecorationStyle::Dotted => StrokeDash::new(vec![thickness; 2], 0.0),
                DecorationStyle::Solid | DecorationStyle::Double | DecorationStyle::Wavy => None,
            };
            if d.style == DecorationStyle::Wavy {
                // Half-waves two thicknesses long, swinging one thickness either side.
                let step = (thickness * 2.0).max(1.0);
                let starts = (0..u16::MAX)
                    .map(|i| step.mul_add(f32::from(i), left))
                    .take_while(|x| *x < right);
                for (i, x) in starts.enumerate() {
                    let next = (x + step).min(right);
                    let swing = if i.is_multiple_of(2) {
                        -thickness
                    } else {
                        thickness
                    };
                    b.quad_to(
                        f32::midpoint(x, next),
                        swing.mul_add(2.0, middle),
                        next,
                        middle,
                    );
                }
            } else {
                b.line_to(right, middle);
            }
            Some(Stroke {
                width: thickness,
                line_cap: LineCap::Butt,
                dash,
                ..Stroke::default()
            })
        }
    };
    let path = b.finish()?;
    Some((
        d.line,
        Decoration {
            path,
            color: d.color,
            stroke,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_bold_thins_as_the_text_grows() {
        assert!((bold_width(9.0) - 9.0 / 24.0).abs() < 1e-5);
        assert!((bold_width(36.0) - 36.0 / 32.0).abs() < 1e-5);
        assert!((bold_width(4.0) - 4.0 / 24.0).abs() < 1e-5);
        let mid = bold_width(22.5) / 22.5;
        assert!(mid < 1.0 / 24.0 && mid > 1.0 / 32.0);
    }

    #[test]
    fn the_pen_flips_y_scales_and_leans() {
        let mut builder = PathBuilder::new();
        let pen = Pen {
            builder: &mut builder,
            x: 10.0,
            y: 50.0,
            scale: 0.5,
            skew: 0.25,
        };
        // 100 units up on the baseline's origin: 50px up, leaning 12.5px right.
        assert_eq!(pen.at(0.0, 100.0), (22.5, 0.0));
        assert_eq!(pen.at(20.0, 0.0), (20.0, 50.0));
    }
}
