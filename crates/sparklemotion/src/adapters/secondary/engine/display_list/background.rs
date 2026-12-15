//! Backgrounds: the colour, then each image layer from the last to the first.
//!
//! A layer is placed by `background-origin`, sized by `background-size`, positioned, and tiled
//! by `background-repeat`; the tiles are cut to the `background-clip` box. Each tile is one
//! item, and at most [`MAX_TILES`] are emitted per layer. A layer whose tiles fit inside the
//! clip box and whose clip has square corners needs no clip item.

use blitz_dom::Node;
use blitz_dom::node::ImageData as BlitzImage;
use style::properties::ComputedValues;
use style::properties::generated::longhands::{
    background_clip::single_value::computed_value::T as Clip,
    background_origin::single_value::computed_value::T as Origin,
};
use style::values::computed::background::BackgroundSize;
use style::values::computed::{BackgroundRepeat, Gradient, Length};
use style::values::generics::image::GenericImage;
use style::values::generics::length::GenericLengthPercentageOrAuto as Lpa;
use style::values::specified::background::BackgroundRepeatKeyword as Repeat;

use crate::domain::clip::ClipShape;
use crate::domain::fill::{Fill, FillItem};
use crate::domain::geometry::{Point, Px, Rect, RoundedRect, Size};
use crate::domain::ids::NodeId;
use crate::domain::image::{ImageFit, ImageItem};
use crate::domain::item::DisplayItem;

use super::clip_text::TextLayers;
use super::diagnostics::DiagnosticKind;
use super::geometry::{BoxGeom, BoxKind, finite};
use super::{Ctx, MAX_LIST, color, gradient};

/// The most tiles one layer emits; the rest of a fine pattern is dropped and reported.
const MAX_TILES: u64 = 256;
/// [`MAX_TILES`] plus one as a float, so a count above the cap is still seen as above it.
const TILE_CAP: f32 = 257.0;

const fn kind_of_clip(c: Clip) -> BoxKind {
    match c {
        Clip::PaddingBox => BoxKind::Padding,
        Clip::ContentBox => BoxKind::Content,
        _ => BoxKind::Border,
    }
}

const fn kind_of_origin(o: Origin) -> BoxKind {
    match o {
        Origin::PaddingBox => BoxKind::Padding,
        Origin::ContentBox => BoxKind::Content,
        Origin::BorderBox => BoxKind::Border,
    }
}

fn cyclic<T>(values: &[T], index: usize) -> Option<&T> {
    values.get(index.checked_rem(values.len())?)
}

/// Where tiles start and how many, along one axis.
struct Axis {
    start: f32,
    stride: f32,
    count: u64,
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the count is clamped to 0..=MAX_TILES+1 first"
)]
fn tile_count(extent: f32, stride: f32) -> u64 {
    if stride > 0.0 && extent.is_finite() {
        (extent / stride).ceil().clamp(0.0, TILE_CAP) as u64
    } else {
        0
    }
}

/// One axis of the tiling. `origin` is the positioning area, `clip` the painting area, `pos`
/// the offset of the first tile from the origin and `tile` the tile length.
fn axis(repeat: Repeat, origin: (f32, f32), clip: (f32, f32), pos: f32, tile: f32) -> Axis {
    match repeat {
        Repeat::NoRepeat => Axis {
            start: origin.0 + pos,
            stride: tile,
            count: 1,
        },
        Repeat::Space => {
            let fit = if tile > 0.0 {
                (origin.1 / tile).floor()
            } else {
                0.0
            };
            if fit < 2.0 {
                Axis {
                    start: origin.0 + pos,
                    stride: tile,
                    count: 1,
                }
            } else {
                let gap = (origin.1 - fit * tile) / (fit - 1.0);
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "fit is 2 to a small count"
                )]
                let count = (fit as u64).min(MAX_TILES + 1);
                Axis {
                    start: origin.0,
                    stride: tile + gap,
                    count,
                }
            }
        }
        Repeat::Repeat | Repeat::Round => {
            // Start at the first tile edge at or before the clip box's left edge.
            let phase = (origin.0 + pos - clip.0).rem_euclid(tile.max(f32::MIN_POSITIVE));
            let start = clip.0 - if phase > 0.0 { tile - phase } else { 0.0 };
            let start = if tile > 0.0 { start } else { origin.0 };
            Axis {
                start,
                stride: tile,
                count: tile_count(clip.0 + clip.1 - start, tile),
            }
        }
    }
}

/// The tile size from `background-size`, for an image of `natural` size or none (gradients).
fn tile_size(size: &BackgroundSize, area: Size, natural: Option<(f32, f32)>) -> (f32, f32) {
    let (aw, ah) = (area.width.0, area.height.0);
    match size {
        BackgroundSize::Cover | BackgroundSize::Contain => match natural {
            Some((w, h)) if w > 0.0 && h > 0.0 => {
                let (rx, ry) = (aw / w, ah / h);
                let ratio = if matches!(size, BackgroundSize::Cover) {
                    rx.max(ry)
                } else {
                    rx.min(ry)
                };
                (w * ratio, h * ratio)
            }
            _ => (aw, ah),
        },
        BackgroundSize::ExplicitSize { width, height } => {
            let w = width.map(|v| v.0.resolve(Length::new(aw)));
            let h = height.map(|v| v.0.resolve(Length::new(ah)));
            match (w, h, natural) {
                (Lpa::LengthPercentage(w), Lpa::LengthPercentage(h), _) => (w.px(), h.px()),
                (Lpa::LengthPercentage(w), Lpa::Auto, Some((nw, nh))) if nw > 0.0 => {
                    (w.px(), nh / nw * w.px())
                }
                (Lpa::Auto, Lpa::LengthPercentage(h), Some((nw, nh))) if nh > 0.0 => {
                    (nw / nh * h.px(), h.px())
                }
                (Lpa::LengthPercentage(w), Lpa::Auto, _) => (w.px(), ah),
                (Lpa::Auto, Lpa::LengthPercentage(h), _) => (aw, h.px()),
                (Lpa::Auto, Lpa::Auto, Some(n)) => n,
                (Lpa::Auto, Lpa::Auto, None) => (aw, ah),
            }
        }
    }
}

/// What a layer paints, before its tile size is known.
enum Paint<'a> {
    Gradient(&'a Gradient),
    Image(crate::domain::ids::ResourceId),
}

/// What a layer paints into each tile. Every tile of a layer has the same size, so a gradient is
/// converted once and each tile holds a clone that shares its stops.
enum Tiled {
    Fill(Fill),
    Image(crate::domain::ids::ResourceId),
}

/// What the layer at `index` paints and the natural size of its image, if it has one.
fn layer_paint<'a>(
    ctx: &mut Ctx<'_>,
    node: &Node,
    image: &'a style::values::computed::Image,
    index: usize,
    id: NodeId,
) -> Option<(Paint<'a>, Option<(f32, f32)>)> {
    match image {
        GenericImage::None => None,
        GenericImage::Gradient(g) => {
            if gradient::too_long(g) {
                ctx.diag.note(DiagnosticKind::ListTruncated, id);
                return None;
            }
            if gradient::approximated(g) {
                ctx.diag.note(DiagnosticKind::GradientSpaceApproximated, id);
            }
            Some((Paint::Gradient(g), None))
        }
        GenericImage::Url(_) => {
            let BlitzImage::Raster(raster) = node
                .element_data()?
                .background_images
                .get(index)
                .and_then(Option::as_ref)
                .map(|r| &r.image)?
            else {
                return None;
            };
            #[expect(
                clippy::cast_precision_loss,
                reason = "an image side is far below 2^24"
            )]
            let natural = (raster.width as f32, raster.height as f32);
            if let Ok(rid) = ctx.resources.image(
                raster.data.id(),
                raster.width,
                raster.height,
                raster.data.data(),
            ) {
                Some((Paint::Image(rid), Some(natural)))
            } else {
                ctx.diag.note(DiagnosticKind::ResourceBudget, id);
                None
            }
        }
        _ => {
            ctx.diag.note(DiagnosticKind::UnsupportedImageValue, id);
            None
        }
    }
}

/// Which of an element's background layers to paint.
#[derive(Debug, Clone, Copy)]
pub(super) enum Layers<'a> {
    /// Every layer.
    All,
    /// Only the layers clipped to text.
    Text(&'a TextLayers),
    /// Only the layers not clipped to text.
    NotText(&'a TextLayers),
}

impl Layers<'_> {
    /// True when layer `index` is painted. The background colour goes with the last layer.
    fn paints(self, index: usize) -> bool {
        match self {
            Self::All => true,
            Self::Text(text) => text.is_text(index),
            Self::NotText(text) => !text.is_text(index),
        }
    }
}

/// Paints the background colour and layers of `node`, except those it clips to its text: they
/// are painted once the text is laid out, cut to its glyphs (see `clip_text`).
pub(super) fn paint(
    ctx: &mut Ctx<'_>,
    node: &Node,
    style: &ComputedValues,
    geom: &BoxGeom,
    id: NodeId,
) {
    match ctx.clip_text.get(&node.id).cloned() {
        Some(text) => paint_layers(ctx, node, style, geom, id, Layers::NotText(&text)),
        None => paint_layers(ctx, node, style, geom, id, Layers::All),
    }
}

/// Paints the background colour and the `which` layers of `node` over `geom`, each with the
/// clip the engine computed for it.
pub(super) fn paint_layers(
    ctx: &mut Ctx<'_>,
    node: &Node,
    style: &ComputedValues,
    geom: &BoxGeom,
    id: NodeId,
    which: Layers<'_>,
) {
    let bg = style.get_background();
    let listed = bg.background_image.0.len();
    if listed > MAX_LIST {
        ctx.diag.note(DiagnosticKind::ListTruncated, id);
    }
    // The lowest layers are the ones dropped: layer 0 is the topmost in CSS.
    let layers = listed.min(MAX_LIST);
    let current = style.clone_color();
    let last = layers.saturating_sub(1);
    let last_clip = cyclic(&bg.background_clip.0, last)
        .copied()
        .map_or(BoxKind::Border, kind_of_clip);
    let skip_colour = ctx.canvas_source == Some(node.id) || !which.paints(last);
    let colour = color::resolve(&bg.background_color, &current);
    if colour.a > 0.0 && !skip_colour {
        ctx.emit(DisplayItem::Fill(FillItem {
            node: id,
            shape: geom.get(last_clip),
            fill: Fill::Solid(colour),
        }));
    }
    for index in (0..layers).rev() {
        if !which.paints(index) {
            continue;
        }
        let Some(image) = bg.background_image.0.get(index) else {
            continue;
        };
        let origin_kind = cyclic(&bg.background_origin.0, index)
            .copied()
            .map_or(BoxKind::Padding, kind_of_origin);
        let clip_kind = cyclic(&bg.background_clip.0, index)
            .copied()
            .map_or(BoxKind::Border, kind_of_clip);
        let (Some(px), Some(py), Some(repeat), Some(size)) = (
            cyclic(&bg.background_position_x.0, index),
            cyclic(&bg.background_position_y.0, index),
            cyclic(&bg.background_repeat.0, index),
            cyclic(&bg.background_size.0, index),
        ) else {
            continue;
        };
        let origin = geom.get(origin_kind).rect;
        let clip = geom.get(clip_kind);
        let Some((paint, natural)) = layer_paint(ctx, node, image, index, id) else {
            continue;
        };
        let (tw, th) = tile_size(size, origin.size, natural);
        if !(tw.is_finite() && th.is_finite() && tw > 0.0 && th > 0.0) {
            continue;
        }
        let pos_x = px.resolve(Length::new(origin.size.width.0 - tw)).px();
        let pos_y = py.resolve(Length::new(origin.size.height.0 - th)).px();
        let BackgroundRepeat(rx, ry) = *repeat;
        let ax = axis(
            rx,
            (origin.origin.x.0, origin.size.width.0),
            (clip.rect.origin.x.0, clip.rect.size.width.0),
            finite(pos_x),
            tw,
        );
        let ay = axis(
            ry,
            (origin.origin.y.0, origin.size.height.0),
            (clip.rect.origin.y.0, clip.rect.size.height.0),
            finite(pos_y),
            th,
        );
        if ax.count.saturating_mul(ay.count) > MAX_TILES {
            ctx.diag.note(DiagnosticKind::TileLimit, id);
            continue;
        }
        let tiled = match paint {
            Paint::Gradient(g) => {
                let Some(fill) = gradient::convert(g, Size::new(Px(tw), Px(th)), &current) else {
                    continue;
                };
                if !ctx.charge(gradient::stop_count(&fill)) {
                    return;
                }
                Tiled::Fill(fill)
            }
            Paint::Image(resource) => Tiled::Image(resource),
        };
        emit_tiles(ctx, id, &tiled, &ax, &ay, (tw, th), clip);
    }
}

fn emit_tiles(
    ctx: &mut Ctx<'_>,
    id: NodeId,
    paint: &Tiled,
    ax: &Axis,
    ay: &Axis,
    tile: (f32, f32),
    clip: RoundedRect,
) {
    let tile_rect = |ix: u64, iy: u64| {
        #[expect(clippy::cast_precision_loss, reason = "a tile index is at most 256")]
        let (fx, fy) = (ix as f32, iy as f32);
        Rect::new(
            Point::new(Px(ax.start + fx * ax.stride), Px(ay.start + fy * ay.stride)),
            Size::new(Px(tile.0), Px(tile.1)),
        )
    };
    let mut tiles = Vec::new();
    for iy in 0..ay.count {
        for ix in 0..ax.count {
            let r = tile_rect(ix, iy);
            if r.intersect(clip.rect).is_some() {
                tiles.push(r);
            }
        }
    }
    let inside = tiles.iter().all(|r| {
        r.origin.x >= clip.rect.origin.x
            && r.origin.y >= clip.rect.origin.y
            && r.right() <= clip.rect.right()
            && r.bottom() <= clip.rect.bottom()
    });
    let needs_clip = !(inside && clip.radii.is_zero());
    let exact = tiles.len() == 1 && tiles.first().is_some_and(|r| *r == clip.rect);
    // A single tile that is the clip box takes its corner radii and needs no clip item.
    if needs_clip && !exact {
        ctx.push_clip(
            id,
            if clip.radii.is_zero() {
                ClipShape::Rect(clip.rect)
            } else {
                ClipShape::Rounded(clip)
            },
        );
    }
    for rect in &tiles {
        let shape = if exact {
            clip
        } else {
            RoundedRect::square(*rect)
        };
        match paint {
            Tiled::Fill(fill) => ctx.emit(DisplayItem::Fill(FillItem {
                node: id,
                shape,
                fill: fill.clone(),
            })),
            Tiled::Image(resource) => ctx.emit(DisplayItem::Image(ImageItem {
                node: id,
                resource: *resource,
                rect: *rect,
                fit: ImageFit::Fill,
                radii: shape.radii,
            })),
        }
    }
    if needs_clip && !exact {
        ctx.pop_clip();
    }
}
