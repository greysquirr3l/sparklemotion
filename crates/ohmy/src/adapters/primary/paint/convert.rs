//! Conversions from domain values to GPUI paint values.
//!
//! The display list is in document CSS pixels; [`Place`] moves it to where the element sits in
//! the window. Colours are gamut-mapped to sRGB (CSS Color 4), because GPUI's renderer is sRGB,
//! and multiplied by the opacity of the stacking contexts around the item.

use gpui::{
    Background, BorderStyle as GpuiBorderStyle, Bounds, ColorSpace as GpuiColorSpace, Corners,
    Edges, Hsla, LinearColorStop, Pixels, Point, Rgba as GpuiRgba, Size, px, solid_background,
};

use crate::domain::border::BorderStyle;
use crate::domain::color::{ColorSpace, Rgba};
use crate::domain::fill::{ColorStop, Fill, LinearGradient, Repeat};
use crate::domain::geometry::{CornerRadii, Point as DomainPoint, Radius, Rect};
use crate::domain::split::LinearPiece;

/// Where document coordinates land in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Place {
    /// The window position of the document's origin.
    pub(super) origin: Point<Pixels>,
}

impl Place {
    /// A domain point in window coordinates.
    #[must_use]
    pub(super) fn point(self, point: DomainPoint) -> Point<Pixels> {
        Point {
            x: self.origin.x + px(point.x.get()),
            y: self.origin.y + px(point.y.get()),
        }
    }

    /// A domain rect in window coordinates.
    #[must_use]
    pub(super) fn bounds(self, rect: Rect) -> Bounds<Pixels> {
        Bounds {
            origin: self.point(rect.origin),
            size: Size {
                width: px(rect.size.width.get().max(0.0)),
                height: px(rect.size.height.get().max(0.0)),
            },
        }
    }
}

/// A domain colour as GPUI colour, gamut-mapped to sRGB and faded by `alpha`.
#[must_use]
pub(super) fn hsla(color: Rgba, alpha: f32) -> Hsla {
    let srgb = color.gamut_mapped_srgb();
    Hsla::from(GpuiRgba {
        r: srgb.r.clamp(0.0, 1.0),
        g: srgb.g.clamp(0.0, 1.0),
        b: srgb.b.clamp(0.0, 1.0),
        a: (srgb.a * alpha).clamp(0.0, 1.0),
    })
}

/// Corner radii as GPUI corners. GPUI's corners are circular; an elliptical radius (raster
/// territory) is approximated by its shorter axis so the shape stays inside the box.
#[must_use]
pub(super) fn corners(radii: CornerRadii) -> Corners<Pixels> {
    let one = |r: Radius| {
        px(if r.is_circular() {
            r.x.get()
        } else {
            r.x.get().min(r.y.get())
        })
    };
    Corners {
        top_left: one(radii.top_left),
        top_right: one(radii.top_right),
        bottom_right: one(radii.bottom_right),
        bottom_left: one(radii.bottom_left),
    }
}

/// Border widths as GPUI edges.
#[must_use]
pub(super) const fn edges(top: f32, right: f32, bottom: f32, left: f32) -> Edges<Pixels> {
    Edges {
        top: px(top),
        right: px(right),
        bottom: px(bottom),
        left: px(left),
    }
}

/// The border style GPUI draws for a CSS style. GPUI's quad draws solid and dashed borders;
/// every other visible style is drawn solid, which is the approximation used when no raster
/// port is attached (the classifier already routed those borders to raster).
#[must_use]
pub(super) const fn border_style(style: BorderStyle) -> GpuiBorderStyle {
    match style {
        BorderStyle::Dashed => GpuiBorderStyle::Dashed,
        BorderStyle::None
        | BorderStyle::Hidden
        | BorderStyle::Solid
        | BorderStyle::Dotted
        | BorderStyle::Double
        | BorderStyle::Groove
        | BorderStyle::Ridge
        | BorderStyle::Inset
        | BorderStyle::Outset => GpuiBorderStyle::Solid,
    }
}

/// A fill GPUI draws exactly: a solid colour, or a two-stop, non-repeating linear gradient in
/// sRGB or Oklab. `None` for anything else.
#[must_use]
pub(super) fn background(fill: &Fill, alpha: f32) -> Option<Background> {
    match fill {
        Fill::Solid(color) => Some(solid_background(hsla(*color, alpha))),
        Fill::Linear(gradient)
            if gradient.repeat == Repeat::Clamp
                && gradient.stops.len() == 2
                && matches!(gradient.space, ColorSpace::Srgb | ColorSpace::Oklab) =>
        {
            let [first, last] = ends(gradient.stops.as_slice())?;
            Some(linear(gradient, first, last, alpha))
        }
        Fill::Linear(_) | Fill::Radial(_) | Fill::Conic(_) => None,
    }
}

/// The nearest fill GPUI can draw, for when the exact one needs a rasteriser that is not there:
/// a linear gradient keeps its first and last stops, and a radial or conic gradient becomes the
/// average of its stops.
#[must_use]
pub(super) fn approximate_background(fill: &Fill, alpha: f32) -> Background {
    if let Some(exact) = background(fill, alpha) {
        return exact;
    }
    let average = |stops: &[ColorStop]| solid_background(hsla(average(stops), alpha));
    match fill {
        Fill::Solid(color) => solid_background(hsla(*color, alpha)),
        Fill::Linear(gradient) => match ends(gradient.stops.as_slice()) {
            Some([first, last]) => linear(gradient, first, last, alpha),
            None => average(gradient.stops.as_slice()),
        },
        Fill::Radial(gradient) => average(gradient.stops.as_slice()),
        Fill::Conic(gradient) => average(gradient.stops.as_slice()),
    }
}

/// The background of one piece of a split gradient: a two-stop gradient running in the
/// gradient's own direction, in its own colour space.
#[must_use]
pub(super) fn piece_background(
    gradient: &LinearGradient,
    piece: &LinearPiece,
    alpha: f32,
) -> Background {
    linear(
        gradient,
        ColorStop {
            offset: 0.0,
            color: piece.from,
        },
        ColorStop {
            offset: 1.0,
            color: piece.to,
        },
        alpha,
    )
}

/// The mean of the stop colours in sRGB.
/// One colour that stands for a fill: itself when solid, else the average of the gradient's
/// stops. Text clipped to a background is painted in it when there is no rasteriser.
pub(super) fn fill_colour(fill: &Fill) -> Rgba {
    match fill {
        Fill::Solid(color) => *color,
        Fill::Linear(gradient) => average(gradient.stops.as_slice()),
        Fill::Radial(gradient) => average(gradient.stops.as_slice()),
        Fill::Conic(gradient) => average(gradient.stops.as_slice()),
    }
}

fn average(stops: &[ColorStop]) -> Rgba {
    let count = f32::from(u16::try_from(stops.len()).unwrap_or(u16::MAX)).max(1.0);
    let sum = stops.iter().fold([0.0_f32; 4], |acc, stop| {
        let c = stop.color.gamut_mapped_srgb();
        [acc[0] + c.r, acc[1] + c.g, acc[2] + c.b, acc[3] + c.a]
    });
    let [r, g, b, a] = sum.map(|channel| channel / count);
    Rgba::srgb(r, g, b, a)
}

fn ends(stops: &[ColorStop]) -> Option<[ColorStop; 2]> {
    Some([*stops.first()?, *stops.last()?])
}

fn linear(gradient: &LinearGradient, first: ColorStop, last: ColorStop, alpha: f32) -> Background {
    let stop = |s: ColorStop| LinearColorStop {
        color: hsla(s.color, alpha),
        percentage: s.offset.clamp(0.0, 1.0),
    };
    let background = gpui::linear_gradient(gradient.angle_degrees, stop(first), stop(last));
    if gradient.space == ColorSpace::Oklab {
        background.color_space(GpuiColorSpace::Oklab)
    } else {
        background
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::fill::{ColorStops, RadialGradient};
    use crate::domain::geometry::{Px, Size as DomainSize};

    fn stops(colors: &[Rgba]) -> ColorStops {
        let denominator =
            f32::from(u8::try_from(colors.len().saturating_sub(1)).unwrap_or(1)).max(1.0);
        let list = colors
            .iter()
            .enumerate()
            .map(|(i, color)| ColorStop {
                offset: f32::from(u8::try_from(i).unwrap_or(0)) / denominator,
                color: *color,
            })
            .collect();
        let Ok(stops) = ColorStops::new(list) else {
            panic!("ordered stops");
        };
        stops
    }

    #[test]
    fn place_moves_document_coordinates_to_the_element_origin() {
        let place = Place {
            origin: Point {
                x: px(10.0),
                y: px(20.0),
            },
        };
        let bounds = place.bounds(Rect::from_xywh(1.0, 2.0, 3.0, -4.0));
        assert_eq!(
            bounds.origin,
            Point {
                x: px(11.0),
                y: px(22.0)
            }
        );
        assert_eq!(bounds.size.height, px(0.0), "negative sizes collapse");
    }

    #[test]
    fn colours_are_gamut_mapped_and_faded() {
        let red = hsla(Rgba::srgb(1.0, 0.0, 0.0, 1.0), 0.5);
        assert!((red.a - 0.5).abs() < 1e-6);
        let p3 = GpuiRgba::from(hsla(Rgba::display_p3(0.0, 1.0, 0.0, 1.0), 1.0));
        assert!(p3.g <= 1.0 && p3.r >= 0.0 && p3.b >= 0.0);
        assert!(p3.g > 0.9, "the mapped green stays green");
    }

    #[test]
    fn elliptical_corners_use_the_shorter_axis() {
        let mut radii = CornerRadii::ZERO;
        radii.top_left = Radius {
            x: Px(8.0),
            y: Px(4.0),
        };
        radii.bottom_right = Radius::circular(Px(6.0));
        let converted = corners(radii);
        assert_eq!(converted.top_left, px(4.0));
        assert_eq!(converted.bottom_right, px(6.0));
    }

    #[test]
    fn only_two_stop_srgb_or_oklab_linear_gradients_are_exact() {
        let red = Rgba::srgb(1.0, 0.0, 0.0, 1.0);
        let blue = Rgba::srgb(0.0, 0.0, 1.0, 1.0);
        let gradient = |n: &[Rgba], space| {
            Fill::Linear(LinearGradient {
                angle_degrees: 180.0,
                stops: stops(n),
                space,
                repeat: Repeat::Clamp,
            })
        };
        assert!(background(&gradient(&[red, blue], ColorSpace::Oklab), 1.0).is_some());
        assert!(background(&gradient(&[red, blue, red], ColorSpace::Srgb), 1.0).is_none());
        assert!(background(&gradient(&[red, blue], ColorSpace::LinearSrgb), 1.0).is_none());
    }

    #[test]
    fn a_radial_gradient_is_approximated_by_its_average_colour() {
        let fill = Fill::Radial(RadialGradient {
            center: DomainPoint::default(),
            radii: DomainSize::new(Px(10.0), Px(10.0)),
            stops: stops(&[
                Rgba::srgb(1.0, 0.0, 0.0, 1.0),
                Rgba::srgb(0.0, 0.0, 1.0, 1.0),
            ]),
            space: ColorSpace::Srgb,
            repeat: Repeat::Clamp,
        });
        assert!(background(&fill, 1.0).is_none());
        let Fill::Radial(gradient) = &fill else {
            panic!("radial");
        };
        let mean = average(gradient.stops.as_slice());
        let close = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert!(
            close(mean.r, 0.5) && close(mean.g, 0.0) && close(mean.b, 0.5),
            "{mean:?}"
        );
        assert_eq!(
            approximate_background(&fill, 1.0),
            solid_background(hsla(mean, 1.0))
        );
    }
}
