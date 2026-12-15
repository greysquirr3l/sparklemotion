//! The native look of check boxes, radio buttons and range sliders.
//!
//! The engine lays these controls out but paints nothing for them, so the builder draws their
//! look inside the content box. `appearance: none` turns the look off, leaving what the
//! author's CSS paints. `accent-color` is read from the property the CSS shim moves it to
//! (`--sparklemotion-accent-color`), which is registered as a colour so it reads back computed.
//!
//! The shapes are Chrome's own: the measurements come from Chrome's rendering of the controls,
//! and Chrome draws them the same way on macOS and on Linux, so a page with a check box in it
//! looks the same in Sparklemotion as in Chrome. Chrome paints the inside of a check box and of a radio
//! button white, whatever colour the page is, and so does the engine.

use blitz_dom::{Node, local_name};

use crate::domain::color::Rgba;
use crate::domain::fill::{Fill, FillItem};
use crate::domain::geometry::{CornerRadii, Point, Px, Radius, Rect, RoundedRect};
use crate::domain::ids::NodeId;
use crate::domain::item::DisplayItem;
use crate::domain::path::{
    FillRule, LineCap, LineJoin, Path, PathCommand, PathItem, PathPaint, Stroke,
};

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

/// The track of a slider, and the line that bounds it.
fn track() -> Rgba {
    Rgba::srgb8(0xef, 0xef, 0xef, 0xff)
}

fn track_edge() -> Rgba {
    Rgba::srgb8(0xb2, 0xb2, 0xb2, 0xff)
}

/// The line that bounds the part of a slider's track that is filled.
fn filled_edge() -> Rgba {
    Rgba::srgb8(0x5b, 0x6a, 0x83, 0xff)
}

/// A computed colour as `rgb(r, g, b)` or `rgba(r, g, b, a)`.
pub(super) fn parse_rgb(text: &str) -> Option<Rgba> {
    let inner = text
        .trim()
        .strip_prefix("rgba(")
        .or_else(|| text.trim().strip_prefix("rgb("))?;
    let inner = inner.strip_suffix(')')?;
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
    let value = ctx
        .doc
        .resolved_style_value(node.id, "--sparklemotion-accent-color");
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

/// A circle, as the path that draws one: four curves, each a quarter of the circle.
fn circle(centre: Point, radius: f32) -> Path {
    // The control point of a quarter circle drawn as a curve: four thirds of the difference
    // between the radius and the chord.
    const K: f32 = 0.552_284_8;
    let (x, y) = (centre.x.0, centre.y.0);
    let (kx, ky) = (radius * K, radius * K);
    let p = |x: f32, y: f32| Point::new(Px(x), Px(y));
    Path {
        commands: vec![
            PathCommand::MoveTo(p(x + radius, y)),
            PathCommand::CubicTo(
                p(x + radius, y + ky),
                p(x + kx, y + radius),
                p(x, y + radius),
            ),
            PathCommand::CubicTo(
                p(x - kx, y + radius),
                p(x - radius, y + ky),
                p(x - radius, y),
            ),
            PathCommand::CubicTo(
                p(x - radius, y - ky),
                p(x - kx, y - radius),
                p(x, y - radius),
            ),
            PathCommand::CubicTo(
                p(x + kx, y - radius),
                p(x + radius, y - ky),
                p(x + radius, y),
            ),
            PathCommand::Close,
        ],
    }
}

/// A check box, as Chrome draws it: a rounded square in the accent colour with a tick in it
/// when the box is checked.
///
/// The measurements are Chrome's, in the fraction of the box's side they hold: the corners are
/// turned by an eighth of the side, and the tick runs through the three points of the box that
/// Chrome's own drawing runs through.
fn checkbox(ctx: &mut Ctx<'_>, id: NodeId, area: Rect, checked: bool, accent: Rgba) {
    let side = area.size.width.0.min(area.size.height.0);
    if checked {
        fill(ctx, id, rounded(area, side * 0.154), accent);
        let at = |fx: f32, fy: f32| {
            Point::new(
                Px(area.origin.x.0 + side * fx),
                Px(area.origin.y.0 + side * fy),
            )
        };
        ctx.emit(DisplayItem::Path(PathItem {
            node: id,
            path: Path {
                commands: vec![
                    PathCommand::MoveTo(at(0.242, 0.542)),
                    PathCommand::LineTo(at(0.381, 0.731)),
                    PathCommand::LineTo(at(0.762, 0.246)),
                ],
            },
            paint: PathPaint::Stroke(Stroke {
                width: Px(side * 0.155),
                fill: Fill::Solid(white()),
                dashes: Vec::new(),
                cap: LineCap::Round,
                join: LineJoin::Round,
            }),
        }));
    } else {
        // An empty box: the grey of the border round it, and the white of the control inside
        // it. The turn of the corner is a pixel smaller inside, so that the two corners share
        // a centre.
        fill(ctx, id, rounded(area, side * 0.154), outline());
        fill(
            ctx,
            id,
            rounded(inset(area, 1.0), side * 0.154 - 1.0),
            white(),
        );
    }
}

/// A radio button, as Chrome draws it: a white inside, a ring round it, and a filled dot in
/// the ring when the button is checked.
fn radio(ctx: &mut Ctx<'_>, id: NodeId, area: Rect, checked: bool, accent: Rgba) {
    let side = area.size.width.0.min(area.size.height.0);
    let centre = Point::new(
        Px(area.origin.x.0 + side / 2.0),
        Px(area.origin.y.0 + side / 2.0),
    );
    // The inside of the button is white, as Chrome paints it: the page's own colour does not
    // show through the ring. The disc reaches a little past the ring's inner edge, so that
    // the ring covers the edge of it.
    ctx.emit(DisplayItem::Path(PathItem {
        node: id,
        path: circle(centre, side * 0.4585),
        paint: PathPaint::Fill {
            fill: Fill::Solid(white()),
            rule: FillRule::NonZero,
        },
    }));
    // The ring is a line round a circle a little smaller than the button, so that the white
    // inside it shows through.
    ctx.emit(DisplayItem::Path(PathItem {
        node: id,
        path: circle(centre, side * 0.4585),
        paint: PathPaint::Stroke(Stroke {
            width: Px(side * 0.0646),
            fill: Fill::Solid(if checked { accent } else { outline() }),
            dashes: Vec::new(),
            cap: LineCap::Butt,
            join: LineJoin::Miter,
        }),
    }));
    if checked {
        // The dot in the ring, drawn as the circle it is: a filled shape with a corner radius
        // of its own is not round enough, and the button is a circle.
        ctx.emit(DisplayItem::Path(PathItem {
            node: id,
            path: circle(centre, side * 0.2992),
            paint: PathPaint::Fill {
                fill: Fill::Solid(accent),
                rule: FillRule::NonZero,
            },
        }));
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

/// A slider, as Chrome draws it: a track across the control, the part of the track up to the
/// thumb filled with the accent colour, and the thumb on it.
///
/// The track is half as tall as the control and a pixel in from its edges, the filled part is
/// bounded by a darker line, and the thumb is a circle a little smaller than the control's
/// height.
fn range(ctx: &mut Ctx<'_>, node: &Node, id: NodeId, content: Rect, accent: Rgba) {
    let height = content.size.height.0;
    let thumb = height - 2.0;
    let track_height = height / 2.0;
    let y = content.origin.y.0 + (height - track_height) / 2.0;
    let left = content.origin.x.0 + 1.0;
    let width = (content.size.width.0 - 2.0).max(0.0);
    let track_rect = Rect::from_xywh(left, y, width, track_height);
    // The track: a line round it, and the pale grey of the track inside the line.
    fill(
        ctx,
        id,
        rounded(track_rect, track_height / 2.0),
        track_edge(),
    );
    fill(
        ctx,
        id,
        rounded(inset(track_rect, 1.0), (track_height - 2.0) / 2.0),
        track(),
    );
    // The thumb's place on the track: the value's share of the track the thumb may travel.
    let travel = (width - thumb).max(0.0);
    let x = left + thumb / 2.0 + travel * range_fraction(node);
    // The filled part of the track, up to the thumb.
    let filled = Rect::from_xywh(left, y, (x - left).max(0.0), track_height);
    fill(ctx, id, rounded(filled, track_height / 2.0), filled_edge());
    fill(
        ctx,
        id,
        rounded(inset(filled, 1.0), (track_height - 2.0) / 2.0),
        accent,
    );
    let knob = Point::new(Px(x), Px(content.origin.y.0 + height / 2.0));
    ctx.emit(DisplayItem::Path(PathItem {
        node: id,
        path: circle(knob, height * 0.4625),
        paint: PathPaint::Fill {
            fill: Fill::Solid(accent),
            rule: FillRule::NonZero,
        },
    }));
}

/// Paints the native look of `node` when it is a check box, radio button or range input and
/// its `appearance` is not `none`.
/// True for `appearance: none`. Stylo parses `appearance` but never applies it, so the CSS shim
/// moves it to `--sparklemotion-appearance` (and `--sparklemotion--webkit-appearance`); without the shim every
/// control keeps its look.
fn appearance_none(ctx: &Ctx<'_>, node: &Node) -> bool {
    [
        "--sparklemotion-appearance",
        "--sparklemotion--webkit-appearance",
    ]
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
    use super::{circle, parse_rgb};
    use crate::domain::color::Rgba;
    use crate::domain::geometry::{Point, Px};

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

    #[test]
    fn a_circle_is_a_path_that_starts_and_ends_where_it_should() {
        let path = circle(Point::new(Px(5.0), Px(7.0)), 3.0);
        let points: Vec<_> = path
            .commands
            .iter()
            .filter_map(|command| match command {
                crate::domain::path::PathCommand::MoveTo(p)
                | crate::domain::path::PathCommand::CubicTo(_, _, p) => Some(*p),
                _ => None,
            })
            .collect();
        assert_eq!(
            points.first().copied(),
            Some(Point::new(Px(8.0), Px(7.0))),
            "the circle starts at its right"
        );
        assert_eq!(
            points.last().copied(),
            Some(Point::new(Px(8.0), Px(7.0))),
            "and comes back to it"
        );
    }
}
