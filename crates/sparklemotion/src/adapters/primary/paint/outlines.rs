//! Glyph runs drawn as vector outlines, for faces GPUI's text system cannot load.
//!
//! GPUI's text systems skip a face as a primary font when it has no Latin `m` (they measure
//! with its width): the Arabic, Devanagari and emoji faces that carry only their own script. The
//! face is then listed under its family name but cannot be asked for by it, and GPUI's own font
//! fallback picks whichever such face it likes, which is not always the one the engine shaped
//! with. Drawing the engine's glyph ids with another face would draw the wrong glyphs.
//!
//! The painter has the face's bytes and the engine's glyph ids and positions, so it draws the
//! outlines itself: one filled path per run. That is exact in glyph shapes and positions; it
//! gives up the glyph atlas (so no subpixel glyph variants and no hinting) and synthetic bold.

use gpui::{FillOptions, FillRule, Hsla, PathBuilder, PathStyle, Pixels, Point, Window, px};
use skrifa::instance::Size;
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};

use crate::domain::geometry::{Point as DomainPoint, Px};
use crate::domain::resources::FontData;
use crate::domain::text::GlyphRunItem;

use super::convert::Place;

/// Maps font units (y up, origin on the baseline) to window pixels (y down).
struct Pen {
    builder: PathBuilder,
    /// The glyph's origin in the window.
    at: Point<Pixels>,
    /// How far a point moves right per unit it sits above the baseline, for synthetic italic.
    skew: f32,
}

impl Pen {
    fn point(&self, x: f32, y: f32) -> Point<Pixels> {
        Point {
            x: self.at.x + px(y.mul_add(self.skew, x)),
            y: self.at.y - px(y),
        }
    }
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        let to = self.point(x, y);
        self.builder.move_to(to);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let to = self.point(x, y);
        self.builder.line_to(to);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (ctrl, to) = (self.point(x1, y1), self.point(x, y));
        self.builder.curve_to(to, ctrl);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b, to) = (self.point(x1, y1), self.point(x2, y2), self.point(x, y));
        self.builder.cubic_bezier_to(to, a, b);
    }

    fn close(&mut self) {
        self.builder.close();
    }
}

/// Paints `run` in `color` as outlines, from `origin` (the run's origin in the document, which
/// a shadow moves). Returns false when nothing could be drawn: the face does not parse, or one
/// of the run's glyphs has no outline in it.
pub(super) fn paint(
    window: &mut Window,
    place: Place,
    face: &FontData,
    run: &GlyphRunItem,
    origin: DomainPoint,
    color: Hsla,
) -> bool {
    let Some(builder) = run_outlines(place, face, run, origin) else {
        return false;
    };
    // A run of spaces draws no contour, and an empty path refuses to build.
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
    true
}

/// The run's glyphs as the contours of one path. `None` when the face cannot draw them.
fn run_outlines(
    place: Place,
    face: &FontData,
    run: &GlyphRunItem,
    origin: DomainPoint,
) -> Option<PathBuilder> {
    let font = FontRef::from_index(face.bytes(), face.face_index).ok()?;
    // Settings for axes the face does not have are ignored, as a shaper ignores them.
    let location = font
        .axes()
        .location(run.variations.iter().map(|v| (Tag::new(&v.tag.0), v.value)));
    let outlines = font.outline_glyphs();
    let skew = run
        .synthesis
        .skew_degrees
        .map_or(0.0, |degrees| degrees.to_radians().tan());
    let mut pen = Pen {
        // TrueType outlines fill with the non-zero rule; GPUI's default is even-odd, which
        // would punch holes where contours of one glyph overlap.
        builder: PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
            fill_rule: FillRule::NonZero,
        })),
        at: Point::default(),
        skew,
    };
    for glyph in &run.glyphs {
        pen.at = place.point(DomainPoint::new(
            Px(origin.x.get() + glyph.x.get()),
            Px(origin.y.get() + glyph.y.get()),
        ));
        let outline = outlines.get(GlyphId::new(glyph.id.0))?;
        outline
            .draw(
                DrawSettings::unhinted(Size::new(run.size.get()), &location),
                &mut pen,
            )
            .ok()?;
    }
    Some(pen.builder)
}
