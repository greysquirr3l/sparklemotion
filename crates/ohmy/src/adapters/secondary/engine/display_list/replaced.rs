//! Replaced and special content: `<img>`, list markers, text inputs, sub-documents.

use blitz_dom::node::{ListItemLayoutPosition, Marker};
use blitz_dom::{LocalName, Node, local_name};
use style::properties::ComputedValues;
use style::properties::generated::longhands::object_fit::computed_value::T as ObjectFit;
use style::values::computed::Length;

use crate::domain::clip::ClipShape;
use crate::domain::geometry::{Point, Px, Rect, RoundedRect, Size};
use crate::domain::ids::NodeId;
use crate::domain::image::{ImageFit, ImageItem};
use crate::domain::item::DisplayItem;
use crate::domain::slot::{SlotItem, SlotName};

use super::diagnostics::DiagnosticKind;
use super::geometry::{BoxGeom, finite};
use super::{Ctx, text};

/// The size an image paints at inside `container` for an `object-fit` (CSS Images 3, 5.5).
fn fitted(container: (f32, f32), natural: (f32, f32), fit: ObjectFit) -> (f32, f32) {
    let (cw, ch) = container;
    let (nw, nh) = natural;
    let contain = || {
        let r = (cw / nw).min(ch / nh);
        (nw * r, nh * r)
    };
    match fit {
        ObjectFit::Fill => container,
        ObjectFit::None => natural,
        ObjectFit::Contain => contain(),
        ObjectFit::Cover => {
            let r = (cw / nw).max(ch / nh);
            (nw * r, nh * r)
        }
        ObjectFit::ScaleDown => {
            let c = contain();
            if nw < c.0 { natural } else { c }
        }
    }
}

const fn domain_fit(fit: ObjectFit) -> ImageFit {
    match fit {
        ObjectFit::Fill => ImageFit::Fill,
        ObjectFit::None => ImageFit::None,
        ObjectFit::Contain => ImageFit::Contain,
        ObjectFit::Cover => ImageFit::Cover,
        ObjectFit::ScaleDown => ImageFit::ScaleDown,
    }
}

/// The `<img>` of an element, placed in its content box.
///
/// With the default `object-position` (50% 50%) the item carries the `object-fit` and the
/// backend centres the image. Any other position is turned into the painted rectangle and
/// clipped to the content box, because the display item has no position field.
pub(super) fn image(
    ctx: &mut Ctx<'_>,
    node: &Node,
    style: &ComputedValues,
    geom: &BoxGeom,
    id: NodeId,
) {
    let Some(element) = node.element_data() else {
        return;
    };
    if ctx.svgs.holds(node.id) {
        svg(ctx, geom, node.id, id);
        return;
    }
    let Some(raster) = element.raster_image_data() else {
        // Blitz holds rendering until every image answered, so an `<img>` with a source and no
        // pixels failed to load or decode (the engine reports which in `take_resource_errors`).
        if node.data.is_element_with_tag_name(&local_name!("img"))
            && node.attr(local_name!("src")).is_some_and(|s| !s.is_empty())
        {
            ctx.diag.note(DiagnosticKind::UndecodableImage, id);
        }
        return;
    };
    let Ok(resource) = ctx.resources.image(
        raster.data.id(),
        raster.width,
        raster.height,
        raster.data.data(),
    ) else {
        ctx.diag.note(DiagnosticKind::UndecodableImage, id);
        return;
    };
    let content = geom.content;
    let fit = style.clone_object_fit();
    let position = style.clone_object_position();
    // A pure percentage resolves to the same fraction of any basis, so 100 px tells which.
    let centred = |lp: &style::values::computed::LengthPercentage| {
        lp.resolve(Length::new(0.0)).px().abs() < f32::EPSILON
            && (lp.resolve(Length::new(100.0)).px() - 50.0).abs() < 1e-3
    };
    if centred(&position.horizontal) && centred(&position.vertical) {
        ctx.emit(DisplayItem::Image(ImageItem {
            node: id,
            resource,
            rect: content.rect,
            fit: domain_fit(fit),
            radii: content.radii,
        }));
        return;
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "an image side is far below 2^24"
    )]
    let natural = (raster.width as f32, raster.height as f32);
    let container = (content.rect.size.width.0, content.rect.size.height.0);
    let painted = fitted(container, natural, fit);
    let x = finite(
        position
            .horizontal
            .resolve(Length::new(container.0 - painted.0))
            .px(),
    );
    let y = finite(
        position
            .vertical
            .resolve(Length::new(container.1 - painted.1))
            .px(),
    );
    let rect = Rect::new(
        Point::new(
            Px(content.rect.origin.x.0 + x),
            Px(content.rect.origin.y.0 + y),
        ),
        Size::new(Px(painted.0), Px(painted.1)),
    );
    ctx.push_clip(
        id,
        if content.radii.is_zero() {
            ClipShape::Rect(content.rect)
        } else {
            ClipShape::Rounded(content)
        },
    );
    ctx.emit(DisplayItem::Image(ImageItem {
        node: id,
        resource,
        rect,
        fit: ImageFit::Fill,
        radii: RoundedRect::default().radii,
    }));
    ctx.pop_clip();
}

/// The slot of a `<gpui-view name="..">`: its content box, at this place in paint order, for
/// the view mounted under the name. A missing or invalid name reserves the box and paints
/// nothing.
pub(super) fn slot(ctx: &mut Ctx<'_>, node: &Node, geom: &BoxGeom, id: NodeId) {
    if !node
        .data
        .is_element_with_tag_name(&LocalName::from("gpui-view"))
    {
        return;
    }
    let Some(slot) = node
        .attr(local_name!("name"))
        .and_then(|name| SlotName::new(name).ok())
    else {
        return;
    };
    ctx.emit(DisplayItem::Slot(SlotItem {
        node: id,
        rect: geom.content.rect,
        slot,
    }));
}

/// An inline `<svg>`, drawn at its content box's size in device pixels, so it stays sharp at
/// any scale. The drawing is kept until the element's source or size changes.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a side is finite and clamped to [1, 4096] before the cast"
)]
fn svg(ctx: &mut Ctx<'_>, geom: &BoxGeom, node: blitz_dom::NodeId, id: NodeId) {
    let content = geom.content;
    let device = |css: f32| {
        let side = (css * ctx.scale).round();
        side.is_finite().then(|| side.clamp(1.0, 4096.0) as u32)
    };
    let (Some(width), Some(height)) = (
        device(content.rect.size.width.0),
        device(content.rect.size.height.0),
    ) else {
        return;
    };
    if content.rect.size.width.0 <= 0.0 || content.rect.size.height.0 <= 0.0 {
        return;
    }
    let Some(drawing) = ctx.svgs.drawing(node, width, height) else {
        // A source that did not parse draws nothing, as in browsers.
        return;
    };
    let Ok(resource) =
        ctx.resources
            .image(drawing.blob, drawing.width, drawing.height, &drawing.pixels)
    else {
        ctx.diag.note(DiagnosticKind::UndecodableImage, id);
        return;
    };
    ctx.emit(DisplayItem::Image(ImageItem {
        node: id,
        resource,
        rect: content.rect,
        fit: ImageFit::Fill,
        radii: content.radii,
    }));
}

/// Text inside a text input, and the outside marker of a list item. `content` is the
/// unscrolled document position of the element's content box.
pub(super) fn special_text(ctx: &mut Ctx<'_>, node: &Node, content: Point) {
    let Some(element) = node.element_data() else {
        return;
    };
    if let Some(input) = element.text_input_data()
        && let Some(layout) = input.editor.try_layout()
    {
        let (dx, dy) = if input.is_multiline {
            (0.0, -input.scroll_offset)
        } else {
            (-input.scroll_offset, 0.0)
        };
        let origin = Point::new(Px(content.x.0 + finite(dx)), Px(content.y.0 + finite(dy)));
        let style = node.primary_styles();
        if let Some(style) = &style {
            super::caret::under(ctx, node, style, &input.editor, origin);
        }
        // An empty field shows its placeholder where the value would be.
        if !super::placeholder::paint(ctx, node, input, origin) {
            text::emit_layout(ctx, layout, node.id, origin);
        }
        if let Some(style) = &style {
            super::caret::over(ctx, node, style, &input.editor, origin);
        }
    }
    if let Some(item) = element.list_item_data.as_deref()
        && let ListItemLayoutPosition::Outside(layout) = &item.position
    {
        let pad = match item.marker {
            Marker::Char(_) => 8.0,
            Marker::String(_) => 0.0,
        };
        let l = node.final_layout();
        let scale = layout.scale().max(f32::MIN_POSITIVE);
        let x = -(layout.full_width() / scale + pad + l.padding.left + l.border.left);
        let first = element
            .inline_layout_data
            .as_ref()
            .and_then(|t| Some((t, t.layout.lines().next()?, layout.lines().next()?)));
        let y = first.map_or(0.0, |(t, line, marker_line)| {
            (line.metrics().baseline - marker_line.metrics().baseline) / scale + t.block_offset
        });
        text::emit_layout(
            ctx,
            layout,
            node.id,
            Point::new(Px(content.x.0 + finite(x)), Px(content.y.0 + finite(y))),
        );
    }
    if element.sub_doc_data().is_some() {
        ctx.diag
            .note(DiagnosticKind::ControlSkipped, super::text::owner(node.id));
    }
}
