//! Borders, outlines, and box shadows.

use style::color::AbsoluteColor;
use style::properties::ComputedValues;
use style::values::computed::{BorderStyle, Color, OutlineStyle};
use style::values::generics::image::GenericImage;

use crate::domain::border::{BorderItem, BorderSide, BorderStyle as DomainStyle};
use crate::domain::geometry::{Px, Rect, RoundedRect};
use crate::domain::ids::NodeId;
use crate::domain::item::DisplayItem;
use crate::domain::shadow::{BoxShadowItem, ShadowKind, ShadowLayer};

use super::diagnostics::DiagnosticKind;
use super::geometry::{BoxGeom, finite, inflate};
use super::{Ctx, MAX_LIST, color};

const fn style_of(s: BorderStyle) -> DomainStyle {
    match s {
        BorderStyle::None => DomainStyle::None,
        BorderStyle::Hidden => DomainStyle::Hidden,
        BorderStyle::Solid => DomainStyle::Solid,
        BorderStyle::Dotted => DomainStyle::Dotted,
        BorderStyle::Dashed => DomainStyle::Dashed,
        BorderStyle::Double => DomainStyle::Double,
        BorderStyle::Groove => DomainStyle::Groove,
        BorderStyle::Ridge => DomainStyle::Ridge,
        BorderStyle::Inset => DomainStyle::Inset,
        BorderStyle::Outset => DomainStyle::Outset,
    }
}

fn side(width: f32, style: BorderStyle, c: &Color, current: &AbsoluteColor) -> BorderSide {
    BorderSide {
        width: Px(finite(width).max(0.0)),
        style: style_of(style),
        color: color::resolve(c, current),
    }
}

/// The element's border. `border-image` is skipped (see [`DiagnosticKind::BorderImageSkipped`])
/// and the ordinary border, which the property replaces only when the image loads, still paints.
pub(super) fn border(
    ctx: &mut Ctx<'_>,
    node: &blitz_dom::Node,
    style: &ComputedValues,
    geom: &BoxGeom,
    id: NodeId,
) {
    let b = style.get_border();
    if !matches!(b.border_image_source, GenericImage::None) {
        ctx.diag.note(DiagnosticKind::BorderImageSkipped, id);
    }
    let w = node.final_layout().border;
    let current = style.clone_color();
    let item = BorderItem {
        node: id,
        shape: geom.border,
        top: side(w.top, b.border_top_style, &b.border_top_color, &current),
        right: side(
            w.right,
            b.border_right_style,
            &b.border_right_color,
            &current,
        ),
        bottom: side(
            w.bottom,
            b.border_bottom_style,
            &b.border_bottom_color,
            &current,
        ),
        left: side(w.left, b.border_left_style, &b.border_left_color, &current),
    };
    if item.visible_sides().next().is_some() {
        ctx.emit(DisplayItem::Border(item));
    }
}

/// The outline, drawn outside the border box as a border of its own.
pub(super) fn outline(ctx: &mut Ctx<'_>, style: &ComputedValues, geom: &BoxGeom, id: NodeId) {
    let o = style.get_outline();
    let width = finite(o.outline_width.0.to_f32_px());
    let line = match o.outline_style {
        OutlineStyle::Auto => BorderStyle::Solid,
        OutlineStyle::BorderStyle(s) => s,
    };
    if width <= 0.0 || matches!(line, BorderStyle::None | BorderStyle::Hidden) {
        return;
    }
    let current = style.clone_color();
    let c = color::resolve(&o.outline_color, &current);
    let reach = finite(o.outline_offset.to_f32_px()) + width;
    let rect: Rect = inflate(geom.border.rect, reach);
    let radii = geom.border.radii;
    let grow = |r: crate::domain::geometry::Radius| crate::domain::geometry::Radius {
        x: Px(if r.x.0 > 0.0 { r.x.0 + reach } else { 0.0 }),
        y: Px(if r.y.0 > 0.0 { r.y.0 + reach } else { 0.0 }),
    };
    let side = BorderSide {
        width: Px(width),
        style: style_of(line),
        color: c,
    };
    ctx.emit(DisplayItem::Border(BorderItem {
        node: id,
        shape: RoundedRect::new(
            rect,
            crate::domain::geometry::CornerRadii {
                top_left: grow(radii.top_left),
                top_right: grow(radii.top_right),
                bottom_right: grow(radii.bottom_right),
                bottom_left: grow(radii.bottom_left),
            },
        ),
        top: side,
        right: side,
        bottom: side,
        left: side,
    }));
}

/// Outset or inset box shadows as one item each, layers in CSS order.
pub(super) fn shadows(
    ctx: &mut Ctx<'_>,
    style: &ComputedValues,
    geom: &BoxGeom,
    id: NodeId,
    inset: bool,
) {
    let current = style.clone_color();
    let listed = &style.get_effects().box_shadow.0;
    if inset && listed.len() > MAX_LIST {
        ctx.diag.note(DiagnosticKind::ListTruncated, id);
    }
    // The cap is on the whole CSS list, so the same layers survive in the outset and inset item.
    let layers: Vec<ShadowLayer> = listed
        .iter()
        .take(MAX_LIST)
        .filter(|s| s.inset == inset)
        .map(|s| ShadowLayer {
            kind: if inset {
                ShadowKind::Inset
            } else {
                ShadowKind::Outset
            },
            offset_x: Px(finite(s.base.horizontal.px())),
            offset_y: Px(finite(s.base.vertical.px())),
            blur: Px(finite(s.base.blur.px()).max(0.0)),
            spread: Px(finite(s.spread.px())),
            color: color::resolve(&s.base.color, &current),
        })
        .filter(|l| l.color.a > 0.0)
        .collect();
    if layers.is_empty() || !ctx.charge(layers.len()) {
        return;
    }
    ctx.emit(DisplayItem::BoxShadow(BoxShadowItem {
        node: id,
        shape: if inset { geom.padding } else { geom.border },
        layers,
    }));
}
