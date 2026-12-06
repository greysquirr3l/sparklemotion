//! The editing marks of the focused text input: its selection behind the text, the IME
//! composition underline, and the caret in `caret-color` over it.

use blitz_dom::Node;
use blitz_dom::node::TextBrush;
use parley::BoundingBox;
use parley::PlainEditor;
use style::properties::ComputedValues;
use style::values::generics::color::GenericColorOrAuto;

use crate::adapters::secondary::engine::query::domain_id;
use crate::domain::color::Rgba;
use crate::domain::fill::{Fill, FillItem};
use crate::domain::geometry::{Point, Rect, RoundedRect};
use crate::domain::item::DisplayItem;

use super::geometry::finite;
use super::{Ctx, color};

/// The highlight of selected text in a field.
fn highlight() -> Rgba {
    Rgba::srgb8(0xb4, 0xd5, 0xfe, 0xff)
}

/// How thick the caret and the composition underline are, in CSS pixels.
const LINE: f32 = 1.0;

fn rect(b: BoundingBox, scale: f32, origin: Point) -> Rect {
    #[expect(clippy::cast_possible_truncation, reason = "layout values fit f32")]
    let at = |v: f64| finite(v as f32 / scale);
    Rect::from_xywh(
        origin.x.0 + at(b.x0),
        origin.y.0 + at(b.y0),
        at(b.x1 - b.x0),
        at(b.y1 - b.y0),
    )
}

fn fill(ctx: &mut Ctx<'_>, node: &Node, rect: Rect, color: Rgba) {
    ctx.emit(DisplayItem::Fill(FillItem {
        node: domain_id(node.id),
        shape: RoundedRect::square(rect),
        fill: Fill::Solid(color),
    }));
}

/// The text colour.
fn text_color(style: &ComputedValues) -> Rgba {
    color::resolve(
        &style::values::computed::Color::currentcolor(),
        &style.clone_color(),
    )
}

/// `caret-color`, or the text colour for `auto`.
fn caret_color(style: &ComputedValues) -> Rgba {
    let current = style.clone_color();
    match &style.get_inherited_ui().caret_color.0 {
        GenericColorOrAuto::Color(c) => color::resolve(c, &current),
        GenericColorOrAuto::Auto => text_color(style),
    }
}

/// The selection and the composition underline, painted before the text.
pub(super) fn under(
    ctx: &mut Ctx<'_>,
    node: &Node,
    style: &ComputedValues,
    editor: &PlainEditor<TextBrush>,
    origin: Point,
) {
    if !node.is_focussed() {
        return;
    }
    let scale = editor.get_scale().max(f32::MIN_POSITIVE);
    if !editor.raw_selection().is_collapsed() {
        for (b, _) in editor.selection_geometry() {
            fill(ctx, node, rect(b, scale, origin), highlight());
        }
    }
    if let (Some(compose), Some(layout)) = (editor.raw_compose().clone(), editor.try_layout()) {
        let marked = parley::Selection::new(
            parley::Cursor::from_byte_index(layout, compose.start, parley::Affinity::Downstream),
            parley::Cursor::from_byte_index(layout, compose.end, parley::Affinity::Upstream),
        );
        let text = text_color(style);
        for (b, _) in marked.geometry(layout) {
            let r = rect(b, scale, origin);
            let under = Rect::from_xywh(r.origin.x.0, r.bottom().0 - LINE, r.size.width.0, LINE);
            fill(ctx, node, under, text);
        }
    }
}

/// The caret, painted over the text, when the selection is collapsed.
pub(super) fn over(
    ctx: &mut Ctx<'_>,
    node: &Node,
    style: &ComputedValues,
    editor: &PlainEditor<TextBrush>,
    origin: Point,
) {
    if !node.is_focussed() || !editor.raw_selection().is_collapsed() {
        return;
    }
    let scale = editor.get_scale().max(f32::MIN_POSITIVE);
    if let Some(b) = editor.cursor_geometry(LINE * scale) {
        fill(ctx, node, rect(b, scale, origin), caret_color(style));
    }
}
