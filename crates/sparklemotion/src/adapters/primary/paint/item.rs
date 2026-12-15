//! Painting one primitive with GPUI.
//!
//! Each function draws the closest rendering GPUI allows. Whether that is exact or an
//! approximation is the classifier's call, made before these functions run; the painter
//! reports approximations.

use gpui::{
    BorderStyle as GpuiBorderStyle, BoxShadow, GlyphId as GpuiGlyphId, PaintQuad, PathBuilder,
    PathStyle, Pixels, Point, StrokeOptions, Window, px, transparent_black,
};

use crate::domain::border::{BorderItem, BorderSide, mitre_trapezoids};
use crate::domain::classifier;
use crate::domain::fill::{Fill, FillItem};
use crate::domain::geometry::{Point as DomainPoint, Px, Rect, Size};
use crate::domain::image::ImageItem;
use crate::domain::path::{FillRule, LineCap, LineJoin, PathCommand, PathItem, PathPaint};
use crate::domain::resources::{FontData, ResourceTable};
use crate::domain::shadow::{BoxShadowItem, ShadowKind, ShadowLayer};
use crate::domain::split;
use crate::domain::text::{DecorationLine, DecorationStyle, GlyphRunItem, TextDecoration};

use super::convert::{self, Place};
use super::fonts::{FontRegistry, Instance, Resolved};
use super::images::ImageCache;
use super::outlines;
use super::report::{DegradedKind, Report};

/// What painting one item needs.
pub(super) struct Scope<'a> {
    pub(super) place: Place,
    /// The product of the opacities of the stacking contexts around the item.
    pub(super) alpha: f32,
    pub(super) resources: &'a ResourceTable,
    pub(super) fonts: &'a mut FontRegistry,
    pub(super) images: &'a mut ImageCache,
    pub(super) report: &'a mut Report,
}

pub(super) fn fill(window: &mut Window, scope: &Scope<'_>, item: &FillItem) {
    if let Fill::Linear(gradient) = &item.fill
        && gradient.stops.len() > 2
        && let Some(pieces) = split::linear_pieces(gradient, &item.shape)
    {
        for piece in pieces {
            window.paint_quad(PaintQuad {
                bounds: scope.place.bounds(piece.shape.rect),
                corner_radii: convert::corners(piece.shape.radii),
                background: convert::piece_background(gradient, &piece, scope.alpha),
                border_widths: convert::edges(0.0, 0.0, 0.0, 0.0),
                border_color: transparent_black(),
                border_style: GpuiBorderStyle::Solid,
            });
        }
        return;
    }
    window.paint_quad(PaintQuad {
        bounds: scope.place.bounds(item.shape.rect),
        corner_radii: convert::corners(item.shape.radii),
        background: convert::approximate_background(&item.fill, scope.alpha),
        border_widths: convert::edges(0.0, 0.0, 0.0, 0.0),
        border_color: transparent_black(),
        border_style: GpuiBorderStyle::Solid,
    });
}

/// A border is a quad with a transparent background. GPUI gives a quad one border colour, so
/// sides of different colours are drawn on their own: as the four mitred trapezoids CSS uses
/// when the border has square corners, and as one quad per side otherwise.
pub(super) fn border(window: &mut Window, scope: &Scope<'_>, item: &BorderItem) {
    let width = |side: &BorderSide| {
        if side.is_visible() {
            side.width.get()
        } else {
            0.0
        }
    };
    let quad = |widths: [f32; 4], side: &BorderSide| PaintQuad {
        bounds: scope.place.bounds(item.shape.rect),
        corner_radii: convert::corners(item.shape.radii),
        background: gpui::solid_background(transparent_black()),
        border_widths: convert::edges(widths[0], widths[1], widths[2], widths[3]),
        border_color: convert::hsla(side.color, scope.alpha),
        border_style: convert::border_style(side.style),
    };
    let Some(first) = item.visible_sides().next() else {
        return;
    };
    if item.has_uniform_color() && item.has_uniform_style() {
        let widths = [&item.top, &item.right, &item.bottom, &item.left].map(width);
        window.paint_quad(quad(widths, first));
        return;
    }
    if classifier::trapezoids(item) {
        for trapezoid in mitre_trapezoids(item) {
            polygon(
                window,
                scope,
                trapezoid.corners,
                convert::hsla(trapezoid.side.color, scope.alpha),
            );
        }
        return;
    }
    let sides = [&item.top, &item.right, &item.bottom, &item.left];
    for (index, side) in sides.into_iter().enumerate() {
        if !side.is_visible() {
            continue;
        }
        let mut widths = [0.0; 4];
        if let Some(slot) = widths.get_mut(index) {
            *slot = side.width.get();
        }
        window.paint_quad(quad(widths, side));
    }
}

/// A filled quadrilateral, used for the mitred sides of a border.
fn polygon(window: &mut Window, scope: &Scope<'_>, corners: [DomainPoint; 4], color: gpui::Hsla) {
    let mut builder = PathBuilder::fill();
    builder.move_to(scope.place.point(corners[0]));
    for corner in corners.iter().skip(1) {
        builder.line_to(scope.place.point(*corner));
    }
    builder.close();
    if let Ok(path) = builder.build() {
        window.paint_path(path, gpui::solid_background(color));
    }
}

/// Box shadows arrive in CSS order, first layer topmost, so each kind is painted in reverse.
pub(super) fn box_shadow(window: &mut Window, scope: &Scope<'_>, item: &BoxShadowItem) {
    let bounds = scope.place.bounds(item.shape.rect);
    let corners = convert::corners(item.shape.radii);
    let layers = |kind: ShadowKind| -> Vec<BoxShadow> {
        item.layers
            .iter()
            .filter(|layer| layer.kind == kind)
            .rev()
            .map(|layer: &ShadowLayer| BoxShadow {
                color: convert::hsla(layer.color, scope.alpha),
                offset: Point {
                    x: px(layer.offset_x.get()),
                    y: px(layer.offset_y.get()),
                },
                // CSS's blur radius is twice the Gaussian's standard deviation; GPUI's shader
                // takes the standard deviation. Measured against Chrome by the conformance
                // harness (`chrome/effects/box-shadows.html`).
                blur_radius: px(layer.blur.get().max(0.0) / 2.0),
                spread_radius: px(layer.spread.get()),
                inset: kind == ShadowKind::Inset,
            })
            .collect()
    };
    let outset = layers(ShadowKind::Outset);
    if !outset.is_empty() {
        window.paint_drop_shadows(bounds, corners, &outset);
    }
    let inset = layers(ShadowKind::Inset);
    if !inset.is_empty() {
        window.paint_inset_shadows(bounds, corners, &inset);
    }
}

/// A glyph run, in CSS order: shadows, underline and overline, the glyphs, then line-through.
/// Blurred shadows need a rasteriser and are left out here.
pub(super) fn glyph_run(window: &mut Window, scope: &mut Scope<'_>, run: &GlyphRunItem) {
    let resources = scope.resources;
    let Some(face) = resources.font(run.font) else {
        scope.report.note(run.node, DegradedKind::MissingResource);
        return;
    };
    let instance = Instance {
        variations: &run.variations,
        size: run.size.get(),
    };
    // `None` draws the face's outlines: GPUI cannot load it by name, but the glyphs are known.
    let font = scope.fonts.resolve(window, face, instance);
    if font.is_none() {
        if face.is_color {
            scope.report.note(run.node, DegradedKind::UnresolvedFont);
            return;
        }
        scope
            .report
            .note(run.node, DegradedKind::FontDrawnAsOutlines);
    }
    if !run.synthesis.is_none() {
        scope
            .report
            .note(run.node, DegradedKind::FontSynthesisDropped);
    }
    if font.is_some_and(|f| !f.variations_applied) {
        scope
            .report
            .note(run.node, DegradedKind::FontVariationsDropped);
    }
    if !font.is_some_and(|f| f.is_color) {
        for shadow in run.shadows.iter().rev().filter(|s| s.blur.is_zero()) {
            let offset = DomainPoint::new(
                Px(run.origin.x.get() + shadow.offset_x.get()),
                Px(run.origin.y.get() + shadow.offset_y.get()),
            );
            let color = convert::hsla(shadow.color, scope.alpha);
            glyphs(window, scope, (run, face), font, offset, color);
        }
    }
    let over = |d: &&TextDecoration| d.line != DecorationLine::LineThrough;
    for decoration in run.decorations.iter().filter(over) {
        decorate(window, scope, run, decoration);
    }
    let color = convert::hsla(run.color, scope.alpha);
    glyphs(window, scope, (run, face), font, run.origin, color);
    let through = |d: &&TextDecoration| d.line == DecorationLine::LineThrough;
    for decoration in run.decorations.iter().filter(through) {
        decorate(window, scope, run, decoration);
    }
}

/// Paints the run's glyphs with GPUI's glyph painting, or, when GPUI has no font for the face
/// (`font` is `None`), as outlines.
fn glyphs(
    window: &mut Window,
    scope: &mut Scope<'_>,
    (run, face): (&GlyphRunItem, &FontData),
    font: Option<Resolved>,
    origin: DomainPoint,
    color: gpui::Hsla,
) {
    let Some(font) = font else {
        if !outlines::paint(window, scope.place, face, run, origin, color) {
            scope.report.note(run.node, DegradedKind::UnresolvedFont);
        }
        return;
    };
    let size = px(run.size.get());
    for glyph in &run.glyphs {
        let at = scope.place.point(DomainPoint::new(
            Px(origin.x.get() + glyph.x.get()),
            Px(origin.y.get() + glyph.y.get()),
        ));
        let id = GpuiGlyphId(glyph.id.0);
        let painted = if font.is_color {
            window.paint_emoji(at, font.id, id, size)
        } else {
            window.paint_glyph(at, font.id, id, size, color)
        };
        if painted.is_err() {
            scope.report.note(run.node, DegradedKind::PaintFailed);
        }
    }
}

/// One decoration line. `offset` is from the baseline to the line's top edge, positive down.
fn decorate(window: &mut Window, scope: &mut Scope<'_>, run: &GlyphRunItem, d: &TextDecoration) {
    let thickness = d.thickness.get().max(0.0);
    if thickness <= 0.0 || d.length.get() <= 0.0 {
        return;
    }
    let left = run.origin.x.get() + d.start.get();
    let top = run.origin.y.get() + d.offset.get();
    let color = convert::hsla(d.color, scope.alpha);
    let bar = |top: f32| {
        Rect::new(
            DomainPoint::new(Px(left), Px(top)),
            Size::new(d.length, Px(thickness)),
        )
    };
    match d.style {
        DecorationStyle::Solid => solid_bar(window, scope, bar(top), color),
        DecorationStyle::Double => {
            solid_bar(window, scope, bar(top), color);
            solid_bar(window, scope, bar(thickness.mul_add(2.0, top)), color);
        }
        DecorationStyle::Dashed | DecorationStyle::Dotted | DecorationStyle::Wavy => {
            let middle = top + thickness / 2.0;
            let mut builder = PathBuilder::stroke(px(thickness));
            if d.style == DecorationStyle::Dashed {
                builder = builder.dash_array(&[px(thickness * 3.0), px(thickness * 3.0)]);
            } else if d.style == DecorationStyle::Dotted {
                builder = builder.dash_array(&[px(thickness), px(thickness)]);
            }
            let start = DomainPoint::new(Px(left), Px(middle));
            builder.move_to(scope.place.point(start));
            let right = left + d.length.get();
            if d.style == DecorationStyle::Wavy {
                // Half-waves two thicknesses long, swinging one thickness either side.
                let step = (thickness * 2.0).max(1.0);
                let starts = (0..u16::MAX)
                    .map(|i| step.mul_add(f32::from(i), left))
                    .take_while(|x| *x < right);
                for (i, x) in starts.enumerate() {
                    let next = (x + step).min(right);
                    let swing = if i % 2 == 0 { -thickness } else { thickness };
                    let control = DomainPoint::new(
                        Px(f32::midpoint(x, next)),
                        Px(swing.mul_add(2.0, middle)),
                    );
                    let end = DomainPoint::new(Px(next), Px(middle));
                    builder.curve_to(scope.place.point(end), scope.place.point(control));
                }
            } else {
                builder.line_to(scope.place.point(DomainPoint::new(Px(right), Px(middle))));
            }
            match builder.build() {
                Ok(path) => window.paint_path(path, color),
                Err(_) => scope.report.note(run.node, DegradedKind::PaintFailed),
            }
        }
    }
}

fn solid_bar(window: &mut Window, scope: &Scope<'_>, rect: Rect, color: gpui::Hsla) {
    window.paint_quad(PaintQuad {
        bounds: scope.place.bounds(rect),
        corner_radii: convert::corners(crate::domain::geometry::CornerRadii::ZERO),
        background: gpui::solid_background(color),
        border_widths: convert::edges(0.0, 0.0, 0.0, 0.0),
        border_color: transparent_black(),
        border_style: GpuiBorderStyle::Solid,
    });
}

/// An image placed by its `object-fit` and centred in its box (the builder turns any other
/// `object-position` into a clipped `Fill` image). Images cannot be faded by GPUI, so `alpha`
/// does not apply; the classifier routes faded images to the raster layer.
pub(super) fn image(window: &mut Window, scope: &mut Scope<'_>, item: &ImageItem) {
    let Some(data) = scope.resources.image(item.resource) else {
        scope.report.note(item.node, DegradedKind::MissingResource);
        return;
    };
    let Some(decoded) = scope.images.get(data) else {
        scope.report.note(item.node, DegradedKind::UndecodableImage);
        return;
    };
    let container = item.rect;
    let size = item.fit.fitted(container.size, decoded.natural);
    let painted = Rect::new(
        DomainPoint::new(
            Px(container.origin.x.get() + (container.size.width.get() - size.width.get()) / 2.0),
            Px(container.origin.y.get() + (container.size.height.get() - size.height.get()) / 2.0),
        ),
        size,
    );
    let drawn = window.paint_image(
        scope.place.bounds(container),
        scope.place.bounds(painted),
        convert::corners(item.radii),
        decoded.image,
        0,
        false,
    );
    if drawn.is_err() {
        scope.report.note(item.node, DegradedKind::PaintFailed);
    }
}

/// A filled or stroked path.
pub(super) fn path(window: &mut Window, scope: &mut Scope<'_>, item: &PathItem) {
    let (mut builder, fill) = match &item.paint {
        PathPaint::Fill { fill, rule } => {
            let fill_rule = match rule {
                FillRule::NonZero => gpui::FillRule::NonZero,
                FillRule::EvenOdd => gpui::FillRule::EvenOdd,
            };
            let style = PathStyle::Fill(gpui::FillOptions { fill_rule });
            (PathBuilder::fill().with_style(style), fill)
        }
        PathPaint::Stroke(stroke) => {
            let options = StrokeOptions {
                line_width: stroke.width.get().max(0.0),
                line_cap: match stroke.cap {
                    LineCap::Butt => gpui::LineCap::Butt,
                    LineCap::Round => gpui::LineCap::Round,
                    LineCap::Square => gpui::LineCap::Square,
                },
                line_join: match stroke.join {
                    LineJoin::Miter => gpui::LineJoin::Miter,
                    LineJoin::Round => gpui::LineJoin::Round,
                    LineJoin::Bevel => gpui::LineJoin::Bevel,
                },
                ..StrokeOptions::default()
            };
            let mut builder =
                PathBuilder::stroke(px(options.line_width)).with_style(PathStyle::Stroke(options));
            if !stroke.dashes.is_empty() {
                let dashes: Vec<Pixels> = stroke.dashes.iter().map(|d| px(d.get())).collect();
                builder = builder.dash_array(&dashes);
            }
            (builder, &stroke.fill)
        }
    };
    let at = |p: &DomainPoint| scope.place.point(*p);
    for command in &item.path.commands {
        match command {
            PathCommand::MoveTo(p) => builder.move_to(at(p)),
            PathCommand::LineTo(p) => builder.line_to(at(p)),
            PathCommand::QuadTo(control, end) => builder.curve_to(at(end), at(control)),
            PathCommand::CubicTo(a, b, end) => builder.cubic_bezier_to(at(end), at(a), at(b)),
            PathCommand::Close => builder.close(),
        }
    }
    match builder.build() {
        Ok(built) => window.paint_path(built, convert::approximate_background(fill, scope.alpha)),
        Err(_) => scope.report.note(item.node, DegradedKind::PaintFailed),
    }
}
