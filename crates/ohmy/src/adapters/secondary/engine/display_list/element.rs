//! One element's items before its children, and the items that close it.
//!
//! The order follows Blitz and CSS 2.1 Appendix E for a box: stacking context, `clip-path`,
//! outline, outer shadows, background, inner shadows, border, the overflow clip, then the
//! box's own content (image, text, marker). The children come after, from the walk.

use blitz_dom::{Node, local_name};
use style::computed_values::visibility::T as Visibility;
use style::properties::ComputedValues;
use style::values::computed::{Contain, Overflow};
use style::values::specified::box_::{DisplayInside, DisplayOutside};

use crate::adapters::secondary::engine::query::domain_id;
use crate::domain::clip::{ClipShape, PopClipItem, PushClipItem, ScrollRegion};
use crate::domain::geometry::{Point, Px, Size};
use crate::domain::item::DisplayItem;
use crate::domain::stacking::PopStackingContextItem;

use super::geometry::{BoxGeom, finite};
use super::{Ctx, background, border, clip_path, effects, replaced, text};

/// What the walk needs after an element's opening items are emitted.
pub(super) struct Opened {
    /// Closing items, in the order they were opened (the walk reverses them).
    pub(super) closing: Vec<DisplayItem>,
    /// Where the element's children are placed: the border-box origin less the scroll offset.
    pub(super) content_base: Point,
}

const fn clips(o: Overflow) -> bool {
    !matches!(o, Overflow::Visible)
}

const fn scrolls(o: Overflow) -> bool {
    matches!(o, Overflow::Scroll | Overflow::Auto)
}

/// An overflow clip, and the scroll offset it applied.
struct ClipOut {
    item: PushClipItem,
    scroll: (f32, f32),
}

/// The clip of an element that clips its overflow (or is a text input), with the scroll offset
/// Blitz holds for it. Content inside is moved by that offset, so the clip item records it.
fn overflow_clip(
    ctx: &Ctx<'_>,
    node: &Node,
    style: &ComputedValues,
    geom: &BoxGeom,
    id: crate::domain::ids::NodeId,
) -> Option<ClipOut> {
    let b = style.get_box();
    let display = style.clone_display();
    let is_root = ctx.doc.try_root_element().is_some_and(|r| r.id == node.id);
    let is_text_input = node
        .element_data()
        .is_some_and(|e| e.text_input_data().is_some());
    let contain_paint = b.clone_contain().contains(Contain::PAINT)
        && !display.is_inline_flow()
        && !(display.outside() == DisplayOutside::InternalTable
            && display.inside() != DisplayInside::TableCell);
    let clipping =
        !is_root && (clips(b.overflow_x) || clips(b.overflow_y) || contain_paint || is_text_input);
    if !clipping {
        return None;
    }
    let scroll = *node.scroll_offset();
    #[expect(clippy::cast_possible_truncation, reason = "layout values fit f32")]
    let (sx, sy) = (finite(scroll.x as f32), finite(scroll.y as f32));
    let shape = if is_text_input {
        geom.content
    } else {
        geom.padding
    };
    let overflow = node.scrollable_overflow();
    let scale = f64::from(ctx.scale.max(f32::MIN_POSITIVE));
    #[expect(clippy::cast_possible_truncation, reason = "layout values fit f32")]
    let region =
        (scrolls(b.overflow_x) || scrolls(b.overflow_y) || sx != 0.0 || sy != 0.0).then(|| {
            ScrollRegion {
                offset: Point::new(Px(sx), Px(sy)),
                content_size: Size::new(
                    Px(finite((overflow.width() / scale) as f32)),
                    Px(finite((overflow.height() / scale) as f32)),
                ),
            }
        });
    Some(ClipOut {
        item: PushClipItem {
            node: id,
            shape: if shape.radii.is_zero() {
                ClipShape::Rect(shape.rect)
            } else {
                ClipShape::Rounded(shape)
            },
            scroll: region,
        },
        scroll: (sx, sy),
    })
}

/// The box's own content: an image, its text, a marker, a text input's text.
fn content(
    ctx: &mut Ctx<'_>,
    node: &Node,
    style: &ComputedValues,
    geom: &BoxGeom,
    id: crate::domain::ids::NodeId,
    scroll: (f32, f32),
) {
    replaced::image(ctx, node, style, geom, id);
    let at = Point::new(
        Px(geom.content.rect.origin.x.0 - scroll.0),
        Px(geom.content.rect.origin.y.0 - scroll.1),
    );
    if node.flags.is_inline_root()
        && let Some(inline) = node
            .element_data()
            .and_then(|e| e.inline_layout_data.as_deref())
    {
        let top = Point::new(Px(at.x.0), Px(at.y.0 + finite(inline.block_offset)));
        text::emit_layout(ctx, &inline.layout, node.id, top);
    }
    replaced::special_text(ctx, node, at);
}

/// Emits the opening items of `node` at `origin`, or returns `None` when it paints nothing at
/// all (not rendered, or fully transparent).
pub(super) fn open(
    ctx: &mut Ctx<'_>,
    node: &Node,
    style: &ComputedValues,
    origin: Point,
    flex_item: bool,
) -> Option<Opened> {
    if style.clone_display().is_none()
        || style.get_effects().opacity == 0.0
        || (node.data.is_element_with_tag_name(&local_name!("input"))
            && node.attr(local_name!("type")) == Some("hidden"))
    {
        return None;
    }
    let id = domain_id(node.id);
    // The box may still hold visible descendants, so only its own painting is dropped.
    let visible = style.get_inherited_box().visibility == Visibility::Visible;
    let geom = BoxGeom::of(node, style, origin);
    let mut closing = Vec::new();

    if let Some(push) = effects::stacking_context(ctx, node, style, &geom, flex_item, id) {
        ctx.emit(DisplayItem::PushStackingContext(push));
        closing.push(DisplayItem::PopStackingContext(PopStackingContextItem {
            node: id,
        }));
    }
    if let Some(path) = clip_path::clip_path(ctx, style, &geom, id) {
        ctx.emit(DisplayItem::PushClip(PushClipItem {
            node: id,
            shape: ClipShape::Path(path),
            scroll: None,
        }));
        closing.push(DisplayItem::PopClip(PopClipItem { node: id }));
    }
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
    let mut scroll = (0.0, 0.0);
    if let Some(clip) = overflow_clip(ctx, node, style, &geom, id) {
        scroll = clip.scroll;
        ctx.emit(DisplayItem::PushClip(clip.item));
        closing.push(DisplayItem::PopClip(PopClipItem { node: id }));
    }
    if visible {
        content(ctx, node, style, &geom, id, scroll);
    }
    Some(Opened {
        closing,
        content_base: Point::new(Px(origin.x.0 - scroll.0), Px(origin.y.0 - scroll.1)),
    })
}
