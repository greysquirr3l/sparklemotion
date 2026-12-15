//! The snap areas of a document: where its scroll containers snap to.
//!
//! The CSS shim moves `scroll-snap-type`, `scroll-snap-align` and `scroll-snap-stop` to
//! `--sparklemotion-*` custom properties, because the style engine drops them at parse time. The
//! builder reads them back from the computed style, finds the containers that snap, and
//! works out which areas belong to which container.
//!
//! An area belongs to the nearest ancestor that sets `scroll-snap-type`. A box that sets it
//! captures the areas below it, so they snap in it and not in an outer scroller.

use std::collections::HashMap;

use blitz_dom::{BaseDocument, NodeId};
use style::properties::ComputedValues;

use crate::domain::geometry::{Point, Px, Rect, Size};
use crate::domain::ids::NodeId as DomainNodeId;
use crate::domain::snap::{SnapAlign, SnapContainer, SnapStop, SnapTarget, SnapType};
use crate::domain::spatial::{SpatialId, SpatialKind};

use super::super::computed::length::{Bases, DEFAULT_FONT_SIZE, px};
use super::super::computed::{ScrollPadding, scroll_padding};
use super::super::query::{blitz_id, domain_id};
use super::Ctx;
use super::geometry::BoxGeom;

/// The custom property the shim moved `scroll-snap-type` to.
const TYPE: &str = "--sparklemotion-scroll-snap-type";
/// The custom property the shim moved `scroll-snap-align` to.
const ALIGN: &str = "--sparklemotion-scroll-snap-align";
/// The custom property the shim moved `scroll-snap-stop` to.
const STOP: &str = "--sparklemotion-scroll-snap-stop";

/// How a container snaps on each axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Snapping {
    /// The horizontal axis.
    pub(super) x: SnapType,
    /// The vertical axis.
    pub(super) y: SnapType,
}

impl Snapping {
    /// True when the container snaps on neither axis.
    fn none(self) -> bool {
        self.x == SnapType::None && self.y == SnapType::None
    }
}

/// The type a `scroll-snap-type` value declares.
fn parse_type(value: &str) -> Snapping {
    let mut x = false;
    let mut y = false;
    let mut strictness = SnapType::Proximity;
    for word in value.split_whitespace() {
        match word.to_ascii_lowercase().as_str() {
            "x" | "inline" => x = true,
            "y" | "block" => y = true,
            "both" => {
                x = true;
                y = true;
            }
            "mandatory" => strictness = SnapType::Mandatory,
            "proximity" => strictness = SnapType::Proximity,
            _ => {}
        }
    }
    Snapping {
        x: if x { strictness } else { SnapType::None },
        y: if y { strictness } else { SnapType::None },
    }
}

/// The alignment one word of a `scroll-snap-align` value names.
fn align_of(word: &str) -> SnapAlign {
    match word.to_ascii_lowercase().as_str() {
        "start" => SnapAlign::Start,
        "center" => SnapAlign::Center,
        "end" => SnapAlign::End,
        _ => SnapAlign::None,
    }
}

/// The alignment a `scroll-snap-align` value declares: the vertical axis and the horizontal
/// one.
///
/// The first value is the block axis, which is the vertical one in a horizontal writing mode,
/// and the second is the inline axis. One value alone applies to both.
fn parse_align(value: &str) -> (SnapAlign, SnapAlign) {
    let mut words = value.split_whitespace();
    let first = words.next().map_or(SnapAlign::None, align_of);
    words
        .next()
        .map_or((first, first), |second| (first, align_of(second)))
}

/// The stop a `scroll-snap-stop` value declares.
fn parse_stop(value: &str) -> SnapStop {
    if value.trim().eq_ignore_ascii_case("always") {
        SnapStop::Always
    } else {
        SnapStop::Normal
    }
}

/// The type the element declares.
fn declared_type(doc: &BaseDocument, node: NodeId) -> Snapping {
    parse_type(&doc.resolved_style_value(node, TYPE))
}

/// The font size an element has, in pixels.
fn font_size(doc: &BaseDocument, node: NodeId) -> f32 {
    px(&doc.resolved_style_value(node, "font-size")).unwrap_or(DEFAULT_FONT_SIZE)
}

/// The snapport of a container: its scrollport less the `scroll-padding` on each side.
///
/// The snapport is in the coordinates of the container's content, so its origin says how far
/// it sits from the start of the scrollport.
fn snapport(scrollport: Rect, padding: ScrollPadding) -> Rect {
    Rect::new(
        Point::new(Px(padding.left), Px(padding.top)),
        Size::new(
            Px((scrollport.size.width.0 - padding.left - padding.right).max(0.0)),
            Px((scrollport.size.height.0 - padding.top - padding.bottom).max(0.0)),
        ),
    )
}

/// The alignment the element declares: the vertical axis and the horizontal one.
fn declared_align(doc: &BaseDocument, node: NodeId) -> (SnapAlign, SnapAlign) {
    parse_align(&doc.resolved_style_value(node, ALIGN))
}

/// The stop the element declares.
fn declared_stop(doc: &BaseDocument, node: NodeId) -> SnapStop {
    parse_stop(&doc.resolved_style_value(node, STOP))
}

/// The containers of the document that snap, with the areas they snap to.
pub(super) fn collect(ctx: &Ctx<'_>) -> Vec<SnapContainer> {
    // The scroll frames of the document, by the element that scrolls.
    let mut frames: HashMap<DomainNodeId, (SpatialId, Rect, Size)> = HashMap::new();
    for (index, node) in ctx.spatial.iter().enumerate() {
        if let SpatialKind::Scroll {
            scrollport,
            content_size,
            offset: _,
        } = node.kind
        {
            let Ok(id) = u32::try_from(index) else {
                continue;
            };
            let range = crate::domain::spatial::scroll_range(scrollport, content_size);
            frames.insert(node.node, (SpatialId(id), scrollport, range));
        }
    }
    // The viewport, which a viewport-relative length is a share of.
    let viewport = ctx
        .spatial
        .iter()
        .find_map(|node| match node.kind {
            SpatialKind::Root { viewport } => Some(viewport.size),
            _ => None,
        })
        .unwrap_or_default();
    // The root element's font size, which a `rem` is a share of.
    let root_font_size = ctx
        .doc
        .try_root_element()
        .map_or(DEFAULT_FONT_SIZE, |root| font_size(ctx.doc, root.id));
    let mut containers: Vec<SnapContainer> = Vec::new();
    for (node, (frame, scrollport, range)) in &frames {
        let Some(element) = ctx.doc.get_node(blitz_id(*node)) else {
            continue;
        };
        let snapping = declared_type(ctx.doc, element.id);
        if snapping.none() {
            continue;
        }
        let mut targets = Vec::new();
        areas(ctx, element.id, *scrollport, &mut targets);
        if targets.is_empty() {
            // A container with no area on either axis has nothing to snap to.
            continue;
        }
        containers.push(SnapContainer {
            node: *node,
            frame: *frame,
            snapport: snapport(
                *scrollport,
                scroll_padding(
                    |name| ctx.doc.resolved_style_value(element.id, name),
                    &Bases {
                        scrollport: scrollport.size,
                        viewport,
                        font_size: font_size(ctx.doc, element.id),
                        root_font_size,
                    },
                ),
            ),
            max: *range,
            x: snapping.x,
            y: snapping.y,
            targets,
        });
    }
    containers
}

/// The areas under `container`, in tree order.
///
/// A box that sets `scroll-snap-type` captures the areas below it, so the walk stops there.
fn areas(ctx: &Ctx<'_>, container: NodeId, scrollport: Rect, out: &mut Vec<SnapTarget>) {
    let Some(node) = ctx.doc.get_node(container) else {
        return;
    };
    let mut stack: Vec<NodeId> = node.children.iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        let Some(child) = ctx.doc.get_node(id) else {
            continue;
        };
        if child.element_data().is_none() {
            continue;
        }
        let Some(context) = ctx.contexts.get(&id) else {
            continue;
        };
        let (vertical, horizontal) = declared_align(ctx.doc, id);
        if vertical != SnapAlign::None || horizontal != SnapAlign::None {
            let Some(styles) = child.primary_styles() else {
                continue;
            };
            let style: &ComputedValues = &styles;
            let geom = BoxGeom::of(child, style, context.origin);
            out.push(SnapTarget {
                node: domain_id(id),
                x: horizontal,
                y: vertical,
                stop: declared_stop(ctx.doc, id),
                area: Rect::new(
                    Point::new(
                        Px(geom.border.rect.origin.x.0 - scrollport.origin.x.0),
                        Px(geom.border.rect.origin.y.0 - scrollport.origin.y.0),
                    ),
                    geom.border.rect.size,
                ),
            });
        }
        if declared_type(ctx.doc, id).none() {
            stack.extend(child.children.iter().rev().copied());
        }
    }
}
