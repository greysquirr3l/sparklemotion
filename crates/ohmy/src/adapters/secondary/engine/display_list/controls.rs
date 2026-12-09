//! The native look of check boxes, radio buttons and range sliders.
//!
//! The engine lays these controls out but paints nothing for them, so the builder draws their
//! platform-neutral look inside the content box: a box or circle with a check or dot in
//! `accent-color` when checked, and a track with a thumb for a range. `appearance: none` turns
//! the look off, leaving what the author's CSS paints. `accent-color` is read from the property
//! the CSS shim moves it to (`--ohmy-accent-color`), which is registered as a colour so it reads
//! back computed.

use blitz_dom::{Node, local_name};

use crate::domain::color::Rgba;
use crate::domain::fill::{Fill, FillItem};
use crate::domain::geometry::{CornerRadii, Point, Px, Radius, Rect, RoundedRect};
use crate::domain::ids::NodeId;
use crate::domain::item::DisplayItem;
use crate::domain::path::{LineCap, LineJoin, Path, PathCommand, PathItem, PathPaint, Stroke};

use super::Ctx;
use super::geometry::BoxGeom;

/// The accent when the author sets none: a system blue.
fn default_accent() -> Rgba {
    Rgba::srgb8(0x00, 0x75, 0xff, 0xff)
}

fn white() -> Rgba {
    Rgba::srgb8(0xff, 0xff, 0xff, 0xff)
}

fn outline() -> Rgba {
    Rgba::srgb8(0x76, 0x76, 0x76, 0xff)
}

fn track() -> Rgba {
    Rgba::srgb8(0xd9, 0xd9, 0xd9, 0xff)
}

/// A computed colour as `rgb(r, g, b)` or `rgba(r, g, b, a)`.
pub(super) fn parse_rgb(text: &str) -> Option<Rgba> {
    let inner = text
        .trim()
        .strip_prefix("rgba(")
        .or_else(|| text.trim().strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let parts: Vec<f32> = inner
        .split(',')
        .map(|p| p.trim().parse::<f32>().ok())
        .collect::<Option<_>>()?;
    let channel = |i: usize| -> Option<u8> {
        let v = parts.get(i)?.round().clamp(0.0, 255.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 0..=255"
        )]
        Some(v as u8)
    };
    let alpha = parts.get(3).copied().unwrap_or(1.0).clamp(0.0, 1.0);
    let [r, g, b] = [channel(0)?, channel(1)?, channel(2)?];
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "alpha is clamped to 0..=1"
    )]
    Some(Rgba::srgb8(r, g, b, (alpha * 255.0).round() as u8))
}

/// The element's `accent-color`, or the default for `auto`.
pub(super) fn accent(ctx: &Ctx<'_>, node: &Node) -> Rgba {
    let value = ctx.doc.resolved_style_value(node.id, "--ohmy-accent-color");
    parse_rgb(&value).unwrap_or_else(default_accent)
}

fn fill(ctx: &mut Ctx<'_>, id: NodeId, shape: RoundedRect, color: Rgba) {
    ctx.emit(DisplayItem::Fill(FillItem {
        node: id,
        shape,
        fill: Fill::Solid(color),
    }));
}

const fn rounded(rect: Rect, r: f32) -> RoundedRect {
    let radius = Radius { x: Px(r), y: Px(r) };
    RoundedRect::new(
        rect,
        CornerRadii {
            top_left: radius,
            top_right: radius,
            bottom_right: radius,
            bottom_left: radius,
        },
    )
}

fn inset(rect: Rect, by: f32) -> Rect {
    Rect::from_xywh(
        rect.origin.x.0 + by,
        rect.origin.y.0 + by,
        (rect.size.width.0 - 2.0 * by).max(0.0),
        (rect.size.height.0 - 2.0 * by).max(0.0),
    )
}

/// A square of the content box's smaller side, centred in it.
fn square(content: Rect) -> Rect {
    let side = content.size.width.0.min(content.size.height.0);
    Rect::from_xywh(
        content.origin.x.0 + (content.size.width.0 - side) / 2.0,
        content.origin.y.0 + (content.size.height.0 - side) / 2.0,
        side,
        side,
    )
}

fn checkbox(ctx: &mut Ctx<'_>, id: NodeId, area: Rect, checked: bool, accent: Rgba) {
    if checked {
        fill(ctx, id, rounded(area, 3.0), accent);
        let at = |fx: f32, fy: f32| {
            Point::new(
                Px(area.origin.x.0 + area.size.width.0 * fx),
                Px(area.origin.y.0 + area.size.height.0 * fy),
            )
        };
        ctx.emit(DisplayItem::Path(PathItem {
            node: id,
            path: Path {
                commands: vec![
                    PathCommand::MoveTo(at(0.22, 0.52)),
                    PathCommand::LineTo(at(0.42, 0.72)),
                    PathCommand::LineTo(at(0.78, 0.3)),
                ],
            },
            paint: PathPaint::Stroke(Stroke {
                width: Px((area.size.width.0 * 0.14).max(1.5)),
                fill: Fill::Solid(white()),
                dashes: Vec::new(),
                cap: LineCap::Round,
                join: LineJoin::Round,
            }),
        }));
    } else {
        fill(ctx, id, rounded(area, 3.0), outline());
        fill(ctx, id, rounded(inset(area, 1.0), 2.0), white());
    }
}

fn radio(ctx: &mut Ctx<'_>, id: NodeId, area: Rect, checked: bool, accent: Rgba) {
    let half = area.size.width.0 / 2.0;
    if checked {
        fill(ctx, id, rounded(area, half), accent);
        let dot = inset(area, area.size.width.0 * 0.3);
        fill(ctx, id, rounded(dot, dot.size.width.0 / 2.0), white());
    } else {
        fill(ctx, id, rounded(area, half), outline());
        fill(ctx, id, rounded(inset(area, 1.0), half - 1.0), white());
    }
}

/// The value of a range input as a fraction of its range.
fn range_fraction(node: &Node) -> f32 {
    let number = |name, default: f32| {
        node.attr(name)
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(default)
    };
    let (min, max) = (
        number(local_name!("min"), 0.0),
        number(local_name!("max"), 100.0),
    );
    let value = number(local_name!("value"), f32::midpoint(min, max));
    if max > min {
        ((value - min) / (max - min)).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn range(ctx: &mut Ctx<'_>, node: &Node, id: NodeId, content: Rect, accent: Rgba) {
    let thumb = content.size.height.0.clamp(8.0, 16.0);
    let height = 4.0_f32;
    let y = content.origin.y.0 + (content.size.height.0 - height) / 2.0;
    let left = content.origin.x.0 + thumb / 2.0;
    let width = (content.size.width.0 - thumb).max(0.0);
    let x = left + width * range_fraction(node);
    let bar = Rect::from_xywh(left, y, width, height);
    fill(ctx, id, rounded(bar, 2.0), track());
    fill(
        ctx,
        id,
        rounded(Rect::from_xywh(left, y, x - left, height), 2.0),
        accent,
    );
    let knob = Rect::from_xywh(
        x - thumb / 2.0,
        content.origin.y.0 + (content.size.height.0 - thumb) / 2.0,
        thumb,
        thumb,
    );
    fill(ctx, id, rounded(knob, thumb / 2.0), accent);
}

/// Paints the native look of `node` when it is a check box, radio button or range input and
/// its `appearance` is not `none`.
/// True for `appearance: none`. Stylo parses `appearance` but never applies it, so the CSS shim
/// moves it to `--ohmy-appearance` (and `--ohmy--webkit-appearance`); without the shim every
/// control keeps its look.
fn appearance_none(ctx: &Ctx<'_>, node: &Node) -> bool {
    ["--ohmy-appearance", "--ohmy--webkit-appearance"]
        .iter()
        .any(|name| ctx.doc.resolved_style_value(node.id, name).trim() == "none")
}

/// The down chevron at the right of a `<select>`'s padding box.
fn chevron(ctx: &mut Ctx<'_>, id: NodeId, padding: Rect) {
    let cx = padding.right().0 - 11.0;
    let cy = padding.origin.y.0 + padding.size.height.0 / 2.0;
    let at = |dx: f32, dy: f32| Point::new(Px(cx + dx), Px(cy + dy));
    ctx.emit(DisplayItem::Path(PathItem {
        node: id,
        path: Path {
            commands: vec![
                PathCommand::MoveTo(at(-4.0, -2.0)),
                PathCommand::LineTo(at(0.0, 2.0)),
                PathCommand::LineTo(at(4.0, -2.0)),
            ],
        },
        paint: PathPaint::Stroke(Stroke {
            width: Px(1.5),
            fill: Fill::Solid(outline()),
            dashes: Vec::new(),
            cap: LineCap::Round,
            join: LineJoin::Round,
        }),
    }));
}

/// Paints the native look of `node` when it is a check box, radio button, range input or select
/// and its `appearance` is not `none`.
pub(super) fn paint(ctx: &mut Ctx<'_>, node: &Node, geom: &BoxGeom, id: NodeId) {
    if appearance_none(ctx, node) {
        return;
    }
    if node.data.is_element_with_tag_name(&local_name!("select")) {
        chevron(ctx, id, geom.padding.rect);
        return;
    }
    if !node.data.is_element_with_tag_name(&local_name!("input")) {
        return;
    }
    let checked = node
        .element_data()
        .and_then(blitz_dom::ElementData::checkbox_input_checked)
        .unwrap_or(false);
    let content = geom.content.rect;
    match node.attr(local_name!("type")) {
        Some("checkbox") => checkbox(ctx, id, square(content), checked, accent(ctx, node)),
        Some("radio") => radio(ctx, id, square(content), checked, accent(ctx, node)),
        Some("range") => range(ctx, node, id, content, accent(ctx, node)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::parse_rgb;
    use crate::domain::color::Rgba;

    #[test]
    fn computed_colours_parse() {
        assert_eq!(
            parse_rgb("rgb(255, 0, 0)"),
            Some(Rgba::srgb8(255, 0, 0, 255))
        );
        assert_eq!(
            parse_rgb("rgba(0, 0, 255, 0.5)"),
            Some(Rgba::srgb8(0, 0, 255, 128))
        );
        assert_eq!(parse_rgb("auto"), None);
    }
}
