//! A hash of what a display list draws.
//!
//! The paint backend caches rasters by this hash: two subtrees that draw the same pixels hash
//! the same, so the second one reuses the pixels the first one produced instead of drawing
//! them again. Coordinates are taken relative to an origin, so a subtree that moves without
//! changing shape keeps its hash and the raster cached for it can be moved rather than drawn
//! again.
//!
//! The hash covers every field that can change the pixels and nothing else.

use super::border::BorderSide;
use super::clip::ClipShape;
use super::color::Rgba;
use super::fill::ColorStop;
use super::geometry::{CornerRadii, Point, Radius, Rect, RoundedRect};
use super::item::DisplayItem;
use super::path::PathPaint;
use super::shadow::TextShadow;
use super::stacking::{Filter, Mask, Transform};
use super::text::TextDecoration;

const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const PRIME: u64 = 0x0000_0100_0000_01b3;

/// Mixes bytes into the hash.
fn mix(state: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *state ^= u64::from(*byte);
        *state = state.wrapping_mul(PRIME);
    }
}

/// Mixes a number into the hash. The bits are mixed, so `-0.0` and `0.0` differ and NaN is
/// stable.
fn number(state: &mut u64, value: f32) {
    mix(state, &value.to_bits().to_le_bytes());
}

/// Mixes a whole number into the hash.
fn integer(state: &mut u64, value: u64) {
    mix(state, &value.to_le_bytes());
}

/// Mixes a colour into the hash, in the space it is stored in.
fn mix_color(state: &mut u64, value: &Rgba) {
    number(state, value.r);
    number(state, value.g);
    number(state, value.b);
    number(state, value.a);
    integer(
        state,
        match value.space {
            super::color::RgbSpace::Srgb => 0u64,
            super::color::RgbSpace::LinearSrgb => 1,
            super::color::RgbSpace::DisplayP3 => 2,
        },
    );
}

/// Steps per CSS pixel at which positions and sizes are hashed: 1/64 of a device pixel even at
/// 4x, so content that hashes the same draws the same pixels.
const GRID: f32 = 256.0;

/// Mixes a length into the hash on the [`GRID`]. Content measured from a different origin picks
/// up rounding noise in the last bits (`(x + r cos a) - x` is not exactly `r cos a`), and a hash
/// of the exact bits would treat a moved subtree as new content.
fn length(state: &mut u64, value: f32) {
    // `+ 0.0` folds -0.0 into 0.0, which rounding produces for tiny negative noise.
    number(state, (value * GRID).round() + 0.0);
}

/// Mixes a point into the hash, relative to `origin`.
fn mix_point(state: &mut u64, value: Point, origin: Point) {
    length(state, value.x.get() - origin.x.get());
    length(state, value.y.get() - origin.y.get());
}

/// Mixes a rectangle into the hash, relative to `origin`.
fn mix_rect(state: &mut u64, value: Rect, origin: Point) {
    mix_point(state, value.origin, origin);
    length(state, value.size.width.get());
    length(state, value.size.height.get());
}

/// Mixes a radius into the hash.
fn mix_radius(state: &mut u64, value: Radius) {
    number(state, value.x.get());
    number(state, value.y.get());
}

/// Mixes corner radii into the hash.
fn mix_radii(state: &mut u64, value: CornerRadii) {
    mix_radius(state, value.top_left);
    mix_radius(state, value.top_right);
    mix_radius(state, value.bottom_right);
    mix_radius(state, value.bottom_left);
}

/// Mixes a rounded rectangle into the hash, relative to `origin`.
fn mix_rounded_rect(state: &mut u64, value: RoundedRect, origin: Point) {
    mix_rect(state, value.rect, origin);
    mix_radii(state, value.radii);
}

/// Mixes colour stops into the hash.
fn mix_stops(state: &mut u64, value: &[ColorStop]) {
    integer(state, value.len() as u64);
    for stop in value {
        number(state, stop.offset);
        mix_color(state, &stop.color);
    }
}

/// Mixes a border side into the hash.
fn mix_border_side(state: &mut u64, side: &BorderSide) {
    number(state, side.width.get());
    integer(
        state,
        match side.style {
            super::border::BorderStyle::None => 0u64,
            super::border::BorderStyle::Hidden => 1,
            super::border::BorderStyle::Solid => 2,
            super::border::BorderStyle::Dashed => 3,
            super::border::BorderStyle::Dotted => 4,
            super::border::BorderStyle::Double => 5,
            super::border::BorderStyle::Groove => 6,
            super::border::BorderStyle::Ridge => 7,
            super::border::BorderStyle::Inset => 8,
            super::border::BorderStyle::Outset => 9,
        },
    );
    mix_color(state, &side.color);
}

/// Mixes a filter into the hash.
fn mix_filter(state: &mut u64, value: &Filter) {
    match value {
        Filter::Blur(radius) => {
            integer(state, 0);
            number(state, radius.get());
        }
        // Each kind needs its own tag: `contrast(0.4)` and `opacity(0.4)` share an amount, and
        // one hash for both made the raster cache hand one the other's pixels.
        Filter::Brightness(amount) => {
            integer(state, 1);
            number(state, *amount);
        }
        Filter::Contrast(amount) => {
            integer(state, 4);
            number(state, *amount);
        }
        Filter::Grayscale(amount) => {
            integer(state, 5);
            number(state, *amount);
        }
        Filter::Invert(amount) => {
            integer(state, 6);
            number(state, *amount);
        }
        Filter::Opacity(amount) => {
            integer(state, 7);
            number(state, *amount);
        }
        Filter::Saturate(amount) => {
            integer(state, 8);
            number(state, *amount);
        }
        Filter::Sepia(amount) => {
            integer(state, 9);
            number(state, *amount);
        }
        Filter::HueRotate(degrees) => {
            integer(state, 2);
            number(state, *degrees);
        }
        Filter::DropShadow {
            offset_x,
            offset_y,
            blur,
            color: shadow_color,
        } => {
            integer(state, 3);
            number(state, offset_x.get());
            number(state, offset_y.get());
            number(state, blur.get());
            mix_color(state, shadow_color);
        }
    }
}

/// Mixes a transform into the hash.
fn mix_transform(state: &mut u64, value: &Transform) {
    match value {
        Transform::Identity => integer(state, 0),
        Transform::Affine(affine) => {
            integer(state, 1);
            for part in [affine.a, affine.b, affine.c, affine.d, affine.e, affine.f] {
                number(state, part);
            }
        }
        Transform::Matrix(matrix) => {
            integer(state, 2);
            for column in matrix.columns {
                for part in column {
                    number(state, part);
                }
            }
        }
    }
}

/// Mixes a mask into the hash.
fn mix_mask(state: &mut u64, value: &Mask) {
    match &value.source {
        super::stacking::MaskSource::Image(resource) => {
            integer(state, 0);
            integer(state, resource.0);
        }
        super::stacking::MaskSource::Gradient(fill) => {
            integer(state, 1);
            mix_fill(state, fill, Point::default());
        }
    }
    mix_rect(state, value.rect, Point::default());
    integer(
        state,
        match value.mode {
            super::stacking::MaskMode::Alpha => 0u64,
            super::stacking::MaskMode::Luminance => 1,
        },
    );
}

/// Mixes a text decoration into the hash.
fn mix_decoration(state: &mut u64, value: &TextDecoration) {
    integer(
        state,
        match value.line {
            super::text::DecorationLine::Underline => 0u64,
            super::text::DecorationLine::Overline => 1,
            super::text::DecorationLine::LineThrough => 2,
        },
    );
    integer(
        state,
        match value.style {
            super::text::DecorationStyle::Solid => 0u64,
            super::text::DecorationStyle::Double => 1,
            super::text::DecorationStyle::Dotted => 2,
            super::text::DecorationStyle::Dashed => 3,
            super::text::DecorationStyle::Wavy => 4,
        },
    );
    mix_color(state, &value.color);
    number(state, value.thickness.get());
    number(state, value.offset.get());
    number(state, value.start.get());
    number(state, value.length.get());
}

/// Mixes a text shadow into the hash.
fn mix_text_shadow(state: &mut u64, value: &TextShadow) {
    number(state, value.offset_x.get());
    number(state, value.offset_y.get());
    number(state, value.blur.get());
    mix_color(state, &value.color);
}

/// Mixes a fill into the hash.
fn mix_fill(state: &mut u64, value: &super::fill::Fill, origin: Point) {
    match value {
        super::fill::Fill::Solid(color) => {
            integer(state, 0);
            mix_color(state, color);
        }
        super::fill::Fill::Linear(gradient) => {
            integer(state, 1);
            number(state, gradient.angle_degrees);
            mix_stops(state, gradient.stops.as_slice());
            integer(
                state,
                match gradient.space {
                    super::color::ColorSpace::Srgb => 0u64,
                    super::color::ColorSpace::LinearSrgb => 1,
                    super::color::ColorSpace::DisplayP3 => 2,
                    super::color::ColorSpace::Oklab => 3,
                },
            );
            integer(
                state,
                match gradient.repeat {
                    super::fill::Repeat::Clamp => 0u64,
                    super::fill::Repeat::Repeating => 1,
                },
            );
        }
        super::fill::Fill::Radial(gradient) => {
            integer(state, 2);
            mix_point(state, gradient.center, origin);
            number(state, gradient.radii.width.get());
            number(state, gradient.radii.height.get());
            mix_stops(state, gradient.stops.as_slice());
            integer(
                state,
                match gradient.space {
                    super::color::ColorSpace::Srgb => 0u64,
                    super::color::ColorSpace::LinearSrgb => 1,
                    super::color::ColorSpace::DisplayP3 => 2,
                    super::color::ColorSpace::Oklab => 3,
                },
            );
            integer(
                state,
                match gradient.repeat {
                    super::fill::Repeat::Clamp => 0u64,
                    super::fill::Repeat::Repeating => 1,
                },
            );
        }
        super::fill::Fill::Conic(gradient) => {
            integer(state, 3);
            mix_point(state, gradient.center, origin);
            number(state, gradient.from_degrees);
            mix_stops(state, gradient.stops.as_slice());
            integer(
                state,
                match gradient.space {
                    super::color::ColorSpace::Srgb => 0u64,
                    super::color::ColorSpace::LinearSrgb => 1,
                    super::color::ColorSpace::DisplayP3 => 2,
                    super::color::ColorSpace::Oklab => 3,
                },
            );
            integer(
                state,
                match gradient.repeat {
                    super::fill::Repeat::Clamp => 0u64,
                    super::fill::Repeat::Repeating => 1,
                },
            );
        }
    }
}

/// Mixes one item into the hash.
fn mix_item(state: &mut u64, value: &DisplayItem, origin: Point) {
    match value {
        DisplayItem::Fill(fill) => mix_fill_item(state, fill, origin),
        DisplayItem::Border(border) => mix_border_item(state, border, origin),
        DisplayItem::BoxShadow(shadow) => mix_shadow_item(state, shadow, origin),
        DisplayItem::GlyphRun(run) => mix_glyph_item(state, run, origin),
        DisplayItem::Image(image) => mix_image_item(state, image, origin),
        DisplayItem::Path(path) => mix_path_item(state, path, origin),
        DisplayItem::PushClip(clip) => mix_clip_item(state, clip, origin),
        DisplayItem::PopClip(_) => integer(state, 7),
        DisplayItem::PushStackingContext(context) => mix_context_item(state, context, origin),
        DisplayItem::PopStackingContext(_) => integer(state, 9),
        DisplayItem::Slot(slot) => mix_slot_item(state, slot, origin),
    }
}

/// Mixes a fill into the hash.
fn mix_fill_item(state: &mut u64, value: &super::fill::FillItem, origin: Point) {
    integer(state, 0);
    mix_rounded_rect(state, value.shape, origin);
    mix_fill(state, &value.fill, origin);
}

/// Mixes a border into the hash.
fn mix_border_item(state: &mut u64, value: &super::border::BorderItem, origin: Point) {
    integer(state, 1);
    mix_rounded_rect(state, value.shape, origin);
    for side in [&value.top, &value.right, &value.bottom, &value.left] {
        mix_border_side(state, side);
    }
}

/// Mixes a box shadow into the hash.
fn mix_shadow_item(state: &mut u64, value: &super::shadow::BoxShadowItem, origin: Point) {
    integer(state, 2);
    mix_rounded_rect(state, value.shape, origin);
    integer(state, value.layers.len() as u64);
    for layer in &value.layers {
        integer(
            state,
            match layer.kind {
                super::shadow::ShadowKind::Inset => 0u64,
                super::shadow::ShadowKind::Outset => 1,
            },
        );
        number(state, layer.offset_x.get());
        number(state, layer.offset_y.get());
        number(state, layer.blur.get());
        number(state, layer.spread.get());
        mix_color(state, &layer.color);
    }
}

/// Mixes a glyph run into the hash.
fn mix_glyph_item(state: &mut u64, value: &super::text::GlyphRunItem, origin: Point) {
    integer(state, 3);
    integer(state, value.font.0);
    mix_point(state, value.origin, origin);
    number(state, value.size.get());
    mix_color(state, &value.color);
    integer(state, value.glyphs.len() as u64);
    for glyph in &value.glyphs {
        integer(state, u64::from(glyph.id.0));
        number(state, glyph.x.get());
        number(state, glyph.y.get());
    }
    integer(state, value.decorations.len() as u64);
    for decoration in &value.decorations {
        mix_decoration(state, decoration);
    }
    integer(state, value.shadows.len() as u64);
    for shadow in value.shadows.iter() {
        mix_text_shadow(state, shadow);
    }
}

/// Mixes an image into the hash.
fn mix_image_item(state: &mut u64, value: &super::image::ImageItem, origin: Point) {
    integer(state, 4);
    integer(state, value.resource.0);
    mix_rect(state, value.rect, origin);
    mix_radii(state, value.radii);
}

/// Mixes a slot into the hash. The view it shows is not part of the list, so only its box and
/// name are.
fn mix_slot_item(state: &mut u64, value: &super::slot::SlotItem, origin: Point) {
    integer(state, 10);
    mix_rect(state, value.rect, origin);
    for byte in value.slot.as_str().bytes() {
        integer(state, u64::from(byte));
    }
}

/// Mixes a path into the hash.
fn mix_path_item(state: &mut u64, value: &super::path::PathItem, origin: Point) {
    integer(state, 5);
    mix_path_commands(state, &value.path.commands, origin);
    match &value.paint {
        PathPaint::Fill { fill, rule } => {
            integer(state, 0);
            mix_fill(state, fill, origin);
            integer(
                state,
                match rule {
                    super::path::FillRule::NonZero => 0u64,
                    super::path::FillRule::EvenOdd => 1,
                },
            );
        }
        PathPaint::Stroke(stroke) => {
            integer(state, 1);
            number(state, stroke.width.get());
            mix_fill(state, &stroke.fill, origin);
            integer(
                state,
                match stroke.cap {
                    super::path::LineCap::Butt => 0u64,
                    super::path::LineCap::Round => 1,
                    super::path::LineCap::Square => 2,
                },
            );
            integer(
                state,
                match stroke.join {
                    super::path::LineJoin::Miter => 0u64,
                    super::path::LineJoin::Round => 1,
                    super::path::LineJoin::Bevel => 2,
                },
            );
            integer(state, stroke.dashes.len() as u64);
            for dash in &stroke.dashes {
                number(state, dash.get());
            }
        }
    }
}

/// Mixes a clip into the hash.
fn mix_clip_item(state: &mut u64, value: &super::clip::PushClipItem, origin: Point) {
    integer(state, 6);
    match &value.shape {
        ClipShape::Rect(rect) => {
            integer(state, 0);
            mix_rect(state, *rect, origin);
        }
        ClipShape::Rounded(rounded) => {
            integer(state, 1);
            mix_rounded_rect(state, *rounded, origin);
        }
        ClipShape::Path(path) => {
            integer(state, 2);
            mix_path_commands(state, &path.commands, origin);
        }
        ClipShape::Text(text) => {
            integer(state, 3);
            mix_rect(state, text.bounds, origin);
            integer(state, text.runs.len() as u64);
            for run in text.runs.iter() {
                mix_glyph_item(state, run, origin);
            }
        }
    }
}

/// Mixes a stacking context into the hash.
fn mix_context_item(
    state: &mut u64,
    value: &super::stacking::PushStackingContextItem,
    origin: Point,
) {
    integer(state, 8);
    mix_rect(state, value.bounds, origin);
    mix_rounded_rect(state, value.border_box, origin);
    integer(
        state,
        match value.isolation {
            super::stacking::Isolation::Auto => 0,
            super::stacking::Isolation::Isolate => 1,
        },
    );
    number(state, value.opacity.get());
    mix_transform(state, &value.transform);
    integer(state, value.filters.len() as u64);
    for filter in &value.filters {
        mix_filter(state, filter);
    }
    integer(state, value.backdrop_filters.len() as u64);
    for filter in &value.backdrop_filters {
        mix_filter(state, filter);
    }
    integer(state, mix_blend_mode(value.blend_mode));
    if let Some(mask) = &value.mask {
        integer(state, 1);
        mix_mask(state, mask);
    } else {
        integer(state, 0);
    }
}

/// Mixes the commands of a path into the hash.
fn mix_path_commands(state: &mut u64, commands: &[super::path::PathCommand], origin: Point) {
    integer(state, commands.len() as u64);
    for command in commands {
        match command {
            super::path::PathCommand::MoveTo(point) => {
                integer(state, 0);
                mix_point(state, *point, origin);
            }
            super::path::PathCommand::LineTo(point) => {
                integer(state, 1);
                mix_point(state, *point, origin);
            }
            super::path::PathCommand::QuadTo(control, end) => {
                integer(state, 2);
                mix_point(state, *control, origin);
                mix_point(state, *end, origin);
            }
            super::path::PathCommand::CubicTo(a, b, end) => {
                integer(state, 3);
                mix_point(state, *a, origin);
                mix_point(state, *b, origin);
                mix_point(state, *end, origin);
            }
            super::path::PathCommand::Close => integer(state, 4),
        }
    }
}

/// A number that tells the blend modes apart.
const fn mix_blend_mode(value: super::stacking::BlendMode) -> u64 {
    match value {
        super::stacking::BlendMode::Normal => 0,
        super::stacking::BlendMode::Multiply => 1,
        super::stacking::BlendMode::Screen => 2,
        super::stacking::BlendMode::Overlay => 3,
        super::stacking::BlendMode::Darken => 4,
        super::stacking::BlendMode::Lighten => 5,
        super::stacking::BlendMode::ColorDodge => 6,
        super::stacking::BlendMode::ColorBurn => 7,
        super::stacking::BlendMode::HardLight => 8,
        super::stacking::BlendMode::SoftLight => 9,
        super::stacking::BlendMode::Difference => 10,
        super::stacking::BlendMode::Exclusion => 11,
        super::stacking::BlendMode::Hue => 12,
        super::stacking::BlendMode::Saturation => 13,
        super::stacking::BlendMode::Color => 14,
        super::stacking::BlendMode::Luminosity => 15,
    }
}

/// A hash of what `items` draw, with their coordinates relative to `origin`.
///
/// Two lists that draw the same pixels hash the same. A list that moves without changing
/// shape keeps its hash, so a raster cached for it can be moved rather than drawn again.
///
/// ```
/// use sparklemotion::domain::fill::{Fill, FillItem};
/// use sparklemotion::domain::geometry::{Point, Px, Rect, RoundedRect};
/// use sparklemotion::domain::hash::content_hash;
/// use sparklemotion::domain::ids::NodeId;
/// use sparklemotion::domain::item::DisplayItem;
///
/// let item = DisplayItem::Fill(FillItem {
///     node: NodeId(1),
///     shape: RoundedRect::square(Rect::from_xywh(10.0, 10.0, 20.0, 20.0)),
///     fill: Fill::Solid(sparklemotion::domain::color::Rgba::BLACK),
/// });
/// let here = content_hash(std::slice::from_ref(&item), Point::new(Px(10.0), Px(10.0)));
/// let there = content_hash(std::slice::from_ref(&item), Point::new(Px(0.0), Px(0.0)));
/// assert_ne!(here, there, "the origin is part of the hash");
/// ```
#[must_use]
pub fn content_hash(items: &[DisplayItem], origin: Point) -> u64 {
    let mut state = OFFSET;
    integer(&mut state, items.len() as u64);
    for entry in items {
        mix_item(&mut state, entry, origin);
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_with_the_same_amount_hash_apart() {
        let hash = |filter: Filter| {
            let mut state = 0_u64;
            mix_filter(&mut state, &filter);
            state
        };
        let kinds = [
            Filter::Brightness(0.4),
            Filter::Contrast(0.4),
            Filter::Grayscale(0.4),
            Filter::Invert(0.4),
            Filter::Opacity(0.4),
            Filter::Saturate(0.4),
            Filter::Sepia(0.4),
            Filter::HueRotate(0.4),
            Filter::Blur(crate::domain::geometry::Px(0.4)),
        ];
        let hashes: std::collections::HashSet<u64> = kinds.iter().map(|f| hash(*f)).collect();
        assert_eq!(
            hashes.len(),
            kinds.len(),
            "contrast(0.4) must not reuse opacity(0.4)'s pixels"
        );
    }
    use crate::domain::border::{BorderItem, BorderStyle};
    use crate::domain::color::Rgba;
    use crate::domain::fill::{Fill, FillItem};
    use crate::domain::geometry::Px;
    use crate::domain::ids::NodeId;

    fn fill(x: f32) -> DisplayItem {
        DisplayItem::Fill(FillItem {
            node: NodeId(1),
            shape: RoundedRect::square(Rect::from_xywh(x, 0.0, 10.0, 10.0)),
            fill: Fill::Solid(Rgba::BLACK),
        })
    }

    #[test]
    fn the_same_content_hashes_the_same() {
        let items = [fill(1.0), fill(2.0)];
        assert_eq!(
            content_hash(&items, Point::default()),
            content_hash(&items, Point::default())
        );
    }

    #[test]
    fn a_moved_list_keeps_its_hash() {
        let here = [fill(1.0), fill(2.0)];
        let moved = [fill(11.0), fill(12.0)];
        assert_eq!(
            content_hash(&here, Point::new(Px(1.0), Px(0.0))),
            content_hash(&moved, Point::new(Px(11.0), Px(0.0))),
            "the same shape at another place hashes the same"
        );
    }

    #[test]
    fn rounding_noise_from_the_move_does_not_change_the_hash() {
        // 70.25 + 12 cos(30 deg) - 59.857... carries different low bits than the same sum at 20.
        let at = |cx: f32| {
            let x = 12.0_f32.mul_add(30.0_f32.to_radians().cos(), cx);
            let origin = Point::new(Px(cx - 12.0), Px(0.0));
            content_hash(&[fill(x)], origin)
        };
        assert_eq!(at(20.0), at(70.25));
        assert_eq!(at(20.0), at(1234.567));
    }

    #[test]
    fn a_visible_change_of_position_or_size_still_changes_the_hash() {
        let origin = Point::default();
        let base = content_hash(&[fill(1.0)], origin);
        assert_ne!(base, content_hash(&[fill(1.0 + 1.0 / 64.0)], origin));
        let mut wider = fill(1.0);
        if let DisplayItem::Fill(item) = &mut wider {
            item.shape.rect.size.width = Px(10.0 + 1.0 / 64.0);
        }
        assert_ne!(base, content_hash(&[wider], origin));
    }

    #[test]
    fn a_different_colour_hashes_differently() {
        let mut red = fill(1.0);
        let DisplayItem::Fill(item) = &mut red else {
            panic!("a fill");
        };
        item.fill = Fill::Solid(Rgba::srgb(1.0, 0.0, 0.0, 1.0));
        assert_ne!(
            content_hash(&[fill(1.0)], Point::default()),
            content_hash(&[red], Point::default())
        );
    }

    #[test]
    fn a_different_border_hashes_differently() {
        let side = BorderSide {
            width: Px(2.0),
            style: BorderStyle::Solid,
            color: Rgba::BLACK,
        };
        let border = DisplayItem::Border(BorderItem {
            node: NodeId(1),
            shape: RoundedRect::square(Rect::from_xywh(0.0, 0.0, 10.0, 10.0)),
            top: side,
            right: side,
            bottom: side,
            left: side,
        });
        assert_ne!(
            content_hash(&[fill(1.0)], Point::default()),
            content_hash(&[border], Point::default())
        );
    }
}
