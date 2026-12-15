//! One element's items before its children, and the items that close it.
//!
//! The order follows Blitz and CSS 2.1 Appendix E for a box: stacking context, `clip-path`,
//! outline, outer shadows, background, inner shadows, border, then the box's own content
//! (image, text, marker) inside its overflow clip. The children come after, from the walk.

use blitz_dom::{Node, local_name};
use style::computed_values::visibility::T as Visibility;
use style::properties::ComputedValues;

use crate::adapters::secondary::engine::query::domain_id;
use crate::domain::clip::ClipShape;
use crate::domain::geometry::{Point, Px};
use crate::domain::item::DisplayItem;
use crate::domain::stacking::PopStackingContextItem;

use super::geometry::BoxGeom;
use super::place::NodeCtx;
use super::{Ctx, background, border, clip_path, clip_text, effects, replaced, text};

/// The box's own content: an image, its text, a marker, a text input's text. Returns the glyph
/// runs of elements that clip their background to text, when there are any.
fn content(
    ctx: &mut Ctx<'_>,
    node: &Node,
    style: &ComputedValues,
    geom: &BoxGeom,
    id: crate::domain::ids::NodeId,
) -> Vec<clip_text::ClipRun> {
    let mut runs = Vec::new();
    replaced::image(ctx, node, style, geom, id);
    replaced::slot(ctx, node, geom, id);
    super::controls::paint(ctx, node, geom, id);
    let at = geom.content.rect.origin;
    if node.flags.is_inline_root()
        && let Some(inline) = node
            .element_data()
            .and_then(|e| e.inline_layout_data.as_deref())
    {
        let top = Point::new(
            at.x,
            Px(at.y.0 + super::geometry::finite(inline.block_offset)),
        );
        super::selection::emit(ctx, &inline.layout, node.id, top);
        runs = text::emit_layout(ctx, &inline.layout, node.id, top);
    }
    replaced::special_text(ctx, node, at);
    runs
}

/// Emits the opening items of `node` at the place `here`, and returns the items that close it,
/// in the order they were opened (the walk reverses them). `None` when it paints nothing at
/// all (not rendered, or fully transparent).
pub(super) fn open(
    ctx: &mut Ctx<'_>,
    node: &Node,
    style: &ComputedValues,
    here: &NodeCtx,
    flex_item: bool,
) -> Option<Vec<DisplayItem>> {
    if style.clone_display().is_none()
        || style.get_effects().opacity == 0.0
        || (node.data.is_element_with_tag_name(&local_name!("input"))
            && node.attr(local_name!("type")) == Some("hidden"))
    {
        return None;
    }
    // A transform that empties the box leaves no area to paint in: the box is gone, and so is
    // everything in it.
    if crate::adapters::secondary::engine::query::transform_empties_the_box(node) {
        return None;
    }
    let id = domain_id(node.id);
    // The box may still hold visible descendants, so only its own painting is dropped.
    let visible = style.get_inherited_box().visibility == Visibility::Visible;
    let geom = BoxGeom::of(node, style, here.origin);
    let mut closing = Vec::new();

    ctx.place = here.group;
    if let Some(push) = effects::stacking_context(ctx, node, style, &geom, flex_item, id) {
        // `clip-path` clips the whole group, so it is the group's clip: everything painted in
        // the group is cut by it, including boxes whose containing block is outside.
        if let Some(path) = clip_path::clip_path(ctx, style, &geom, id) {
            ctx.place.clip = Some(ctx.add_clip(here.own, id, ClipShape::Path(path)));
        }
        ctx.emit(DisplayItem::PushStackingContext(push));
        closing.push(DisplayItem::PopStackingContext(PopStackingContextItem {
            node: id,
        }));
    }
    ctx.place = here.own;
    if visible {
        border::outline(ctx, style, &geom, id);
        border::shadows(ctx, style, &geom, id, false);
        background::paint(ctx, node, style, &geom, id);
        border::shadows(ctx, style, &geom, id, true);
        border::border(ctx, node, style, &geom, id);
        if node.element_data().is_some_and(|e| {
            matches!(
                e.special_data,
                blitz_dom::node::SpecialElementData::TableRoot(_)
            )
        }) {
            ctx.diag.note(super::DiagnosticKind::TablePaintSkipped, id);
        }
    }
    ctx.place = here.children;
    if visible {
        let at = ctx.items.len();
        let runs = content(ctx, node, style, &geom, id);
        if !runs.is_empty() {
            // Backgrounds cut to the glyphs go under the text, where the element's own items sit.
            ctx.place = here.own;
            clip_text::paint(ctx, at, node.id, &geom, runs);
            ctx.place = here.children;
        }
    }
    Some(closing)
}
