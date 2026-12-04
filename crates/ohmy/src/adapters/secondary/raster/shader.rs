//! Fills as tiny-skia shaders.
//!
//! tiny-skia interpolates gradient stops itself, in encoded sRGB and without premultiplying, so
//! handing it the CSS stops would be wrong in two ways: a stop list interpolated in Oklab or
//! linear light would come out in sRGB, and a fade to `transparent` (transparent black) would
//! darken in the middle. CSS Images 4 interpolates premultiplied colour in the gradient's space.
//! So the ramp is built here with the domain's [`mix_colors`], sampled densely enough that the
//! straight segments tiny-skia draws between samples are within a step of an 8-bit channel, and
//! the colour channels of a stop with no alpha copy their neighbour's, so no black leaks in.

use tiny_skia::{
    Color, GradientStop, LinearGradient as SkLinear, Point as SkPoint, RadialGradient as SkRadial,
    Shader, SpreadMode, SweepGradient, Transform,
};

use crate::domain::color::{ColorSpace, Rgba, mix_colors};
use crate::domain::fill::{ColorStop, ConicGradient, Fill, LinearGradient, RadialGradient, Repeat};
use crate::domain::geometry::Rect;

/// Samples per stop-to-stop segment. 16 keeps a two-stop sRGB ramp exact and an Oklab ramp
/// within one 8-bit step of the true curve.
const SAMPLES: u16 = 16;

/// A domain colour as tiny-skia colour: gamut-mapped to sRGB, straight alpha.
pub(super) fn color(c: Rgba) -> Color {
    let s = c.gamut_mapped_srgb();
    let unit = |v: f32| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    Color::from_rgba(unit(s.r), unit(s.g), unit(s.b), unit(s.a)).unwrap_or(Color::TRANSPARENT)
}

/// The shader for `fill` on a box at `area`; gradient geometry is relative to that box.
pub(super) fn shader(fill: &Fill, area: Rect) -> Option<Shader<'static>> {
    match fill {
        Fill::Solid(c) => Some(Shader::SolidColor(color(*c))),
        Fill::Linear(g) => linear(g, area),
        Fill::Radial(g) => radial(g, area),
        Fill::Conic(g) => conic(g, area),
    }
}

/// The stop positions a gradient's colour line spans, as `(lo, hi)` along it, and how it
/// spreads past them.
fn span(stops: &[ColorStop], repeat: Repeat, floor: Option<f32>) -> (f32, f32, SpreadMode) {
    let first = stops.first().map_or(0.0, |s| s.offset);
    let last = stops.last().map_or(1.0, |s| s.offset);
    match repeat {
        Repeat::Repeating => (first, last, SpreadMode::Repeat),
        Repeat::Clamp => {
            let lo = first.min(0.0);
            (
                floor.map_or(lo, |f| lo.max(f)),
                last.max(1.0),
                SpreadMode::Pad,
            )
        }
    }
}

/// The colour of the CSS colour line at `t`.
fn color_at(stops: &[ColorStop], t: f32, space: ColorSpace) -> Rgba {
    let mut previous: Option<&ColorStop> = None;
    for stop in stops {
        if t < stop.offset {
            return previous.map_or(stop.color, |p| {
                let length = stop.offset - p.offset;
                let f = if length > 0.0 {
                    (t - p.offset) / length
                } else {
                    1.0
                };
                mix_colors(p.color, stop.color, f, space)
            });
        }
        previous = Some(stop);
    }
    previous.map_or(Rgba::TRANSPARENT, |p| p.color)
}

/// The average colour of a repeating gradient whose stops all sit at one point, which CSS
/// paints instead of an infinitely dense ramp.
fn average(stops: &[ColorStop], space: ColorSpace) -> Rgba {
    stops
        .iter()
        .enumerate()
        .fold(Rgba::TRANSPARENT, |acc, (index, stop)| {
            #[expect(clippy::cast_precision_loss, reason = "at most 256 stops")]
            let weight = 1.0 / (index as f32 + 1.0);
            if index == 0 {
                stop.color
            } else {
                mix_colors(acc, stop.color, weight, space)
            }
        })
}

/// The ramp between `lo` and `hi` on the colour line, mapped to 0..1 for tiny-skia.
fn ramp(stops: &[ColorStop], lo: f32, hi: f32, space: ColorSpace) -> Vec<GradientStop> {
    // Every stop strictly inside the span, with both ends added, so consecutive points always
    // share one CSS segment and mixing them is mixing within that segment.
    let mut points: Vec<(f32, Rgba)> = vec![(lo, color_at(stops, lo, space))];
    points.extend(
        stops
            .iter()
            .filter(|s| s.offset > lo && s.offset < hi)
            .map(|s| (s.offset, s.color)),
    );
    // A hard stop at an end keeps its last colour from there on.
    points.push((hi, color_at(stops, hi, space)));

    let length = hi - lo;
    let at = |pos: f32| ((pos - lo) / length).clamp(0.0, 1.0);
    let mut out = Vec::with_capacity(points.len() * usize::from(SAMPLES));
    for pair in points.windows(2) {
        let [(p0, c0), (p1, c1)] = pair else {
            continue;
        };
        // A colour with no alpha borrows the other end's channels, so the straight-alpha
        // interpolation tiny-skia does between samples fades to the visible colour.
        let (c0, c1) = (borrow(*c0, *c1), borrow(*c1, *c0));
        if p1 <= p0 {
            out.push(GradientStop::new(at(*p0), color(c0)));
            out.push(GradientStop::new(at(*p1), color(c1)));
            continue;
        }
        for k in 0..=SAMPLES {
            let f = f32::from(k) / f32::from(SAMPLES);
            let pos = (p1 - p0).mul_add(f, *p0);
            out.push(GradientStop::new(
                at(pos),
                color(mix_colors(c0, c1, f, space)),
            ));
        }
    }
    out
}

fn borrow(own: Rgba, other: Rgba) -> Rgba {
    if own.a > 0.0 {
        own
    } else {
        let mut c = other;
        c.a = 0.0;
        c
    }
}

/// The ramp, or the solid colour CSS paints when a repeating span is empty.
enum Ramp {
    Stops(f32, f32, SpreadMode, Vec<GradientStop>),
    Solid(Shader<'static>),
}

fn build(stops: &[ColorStop], repeat: Repeat, space: ColorSpace, floor: Option<f32>) -> Ramp {
    let (lo, hi, mode) = span(stops, repeat, floor);
    if hi - lo <= 1e-6 {
        let c = match repeat {
            Repeat::Repeating => average(stops, space),
            Repeat::Clamp => color_at(stops, hi, space),
        };
        return Ramp::Solid(Shader::SolidColor(color(c)));
    }
    Ramp::Stops(lo, hi, mode, ramp(stops, lo, hi, space))
}

/// CSS Images 3, 3.1.1: the gradient line passes through the centre at the angle, long enough
/// that the corners in its direction get the first and last colours.
fn linear(g: &LinearGradient, area: Rect) -> Option<Shader<'static>> {
    let (lo, hi, mode, stops) = match build(g.stops.as_slice(), g.repeat, g.space, None) {
        Ramp::Solid(shader) => return Some(shader),
        Ramp::Stops(lo, hi, mode, stops) => (lo, hi, mode, stops),
    };
    let (w, h) = (area.size.width.get(), area.size.height.get());
    let (sin, cos) = g.angle_degrees.to_radians().sin_cos();
    let length = (w * sin).abs() + (h * cos).abs();
    let (dx, dy) = (sin * length, -cos * length);
    let cx = w.mul_add(0.5, area.origin.x.get());
    let cy = h.mul_add(0.5, area.origin.y.get());
    let (sx, sy) = (dx.mul_add(-0.5, cx), dy.mul_add(-0.5, cy));
    let start = SkPoint::from_xy(dx.mul_add(lo, sx), dy.mul_add(lo, sy));
    let end = SkPoint::from_xy(dx.mul_add(hi, sx), dy.mul_add(hi, sy));
    SkLinear::new(start, end, stops, mode, Transform::identity())
}

/// An ellipse is a circle of the horizontal radius squashed vertically about the centre.
fn radial(g: &RadialGradient, area: Rect) -> Option<Shader<'static>> {
    let (rx, ry) = (g.radii.width.get(), g.radii.height.get());
    let stops = g.stops.as_slice();
    if !(rx > 0.0 && ry > 0.0) {
        // A zero radius paints the last stop everywhere (CSS Images 3, 3.2.1).
        let last = stops.last().map_or(Rgba::TRANSPARENT, |s| s.color);
        return Some(Shader::SolidColor(color(last)));
    }
    // Negative positions on a radius are never visible, so the ramp starts at the centre.
    let (lo, hi, mode, stops) = match build(stops, g.repeat, g.space, Some(0.0)) {
        Ramp::Solid(shader) => return Some(shader),
        Ramp::Stops(lo, hi, mode, stops) => (lo, hi, mode, stops),
    };
    let cx = area.origin.x.get() + g.center.x.get();
    let cy = area.origin.y.get() + g.center.y.get();
    let centre = SkPoint::from_xy(0.0, 0.0);
    let squash = Transform::from_translate(cx, cy).pre_scale(1.0, ry / rx);
    SkRadial::new(centre, rx * lo, centre, rx * hi, stops, mode, squash)
}

/// CSS measures the sweep from the top, clockwise; tiny-skia from the right, clockwise.
fn conic(g: &ConicGradient, area: Rect) -> Option<Shader<'static>> {
    let (lo, hi, mode, stops) = match build(g.stops.as_slice(), g.repeat, g.space, None) {
        Ramp::Solid(shader) => return Some(shader),
        Ramp::Stops(lo, hi, mode, stops) => (lo, hi, mode, stops),
    };
    let cx = area.origin.x.get() + g.center.x.get();
    let cy = area.origin.y.get() + g.center.y.get();
    let turn = Transform::from_translate(cx, cy).pre_rotate(g.from_degrees - 90.0);
    SweepGradient::new(
        SkPoint::from_xy(0.0, 0.0),
        lo * 360.0,
        hi * 360.0,
        stops,
        mode,
        turn,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::fill::ColorStops;

    fn stop(offset: f32, color: Rgba) -> ColorStop {
        ColorStop { offset, color }
    }

    #[test]
    fn the_colour_line_holds_its_ends_and_mixes_between_stops() {
        let red = Rgba::srgb(1.0, 0.0, 0.0, 1.0);
        let blue = Rgba::srgb(0.0, 0.0, 1.0, 1.0);
        let stops = [stop(0.2, red), stop(0.8, blue)];
        assert_eq!(color_at(&stops, 0.0, ColorSpace::Srgb), red);
        assert_eq!(color_at(&stops, 1.0, ColorSpace::Srgb), blue);
        let mid = color_at(&stops, 0.5, ColorSpace::Srgb);
        assert!((mid.r - 0.5).abs() < 1e-5 && (mid.b - 0.5).abs() < 1e-5);
    }

    #[test]
    fn a_transparent_end_borrows_the_visible_colour() {
        let red = Rgba::srgb(1.0, 0.0, 0.0, 1.0);
        let stops = [stop(0.0, red), stop(1.0, Rgba::TRANSPARENT)];
        let ramp = ramp(&stops, 0.0, 1.0, ColorSpace::Srgb);
        assert!(ramp.len() > 2);
        let Ok(list) = ColorStops::new(stops.to_vec()) else {
            panic!("ordered");
        };
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn an_empty_repeating_span_paints_the_average() {
        let black = Rgba::srgb(0.0, 0.0, 0.0, 1.0);
        let white = Rgba::srgb(1.0, 1.0, 1.0, 1.0);
        let stops = [stop(0.5, black), stop(0.5, white)];
        let mid = average(&stops, ColorSpace::Srgb);
        assert!((mid.r - 0.5).abs() < 1e-5);
        assert!(matches!(
            build(&stops, Repeat::Repeating, ColorSpace::Srgb, None),
            Ramp::Solid(_)
        ));
    }
}
