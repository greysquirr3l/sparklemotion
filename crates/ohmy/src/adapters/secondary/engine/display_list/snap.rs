//! The snap areas of a document: where its scroll containers snap to.
//!
//! The CSS shim moves `scroll-snap-type`, `scroll-snap-align` and `scroll-snap-stop` to
//! `--ohmy-*` custom properties, because the style engine drops them at parse time. The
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

use super::super::query::{blitz_id, domain_id};
use super::Ctx;
use super::geometry::BoxGeom;

/// The custom property the shim moved `scroll-snap-type` to.
const TYPE: &str = "--ohmy-scroll-snap-type";
/// The custom property the shim moved `scroll-snap-align` to.
const ALIGN: &str = "--ohmy-scroll-snap-align";
/// The custom property the shim moved `scroll-snap-stop` to.
const STOP: &str = "--ohmy-scroll-snap-stop";
/// The custom property the shim moved the `scroll-padding` shorthand to.
const PADDING: &str = "--ohmy-scroll-padding";
/// The custom property the shim moved `scroll-padding-top` to.
const PADDING_TOP: &str = "--ohmy-scroll-padding-top";
/// The custom property the shim moved `scroll-padding-right` to.
const PADDING_RIGHT: &str = "--ohmy-scroll-padding-right";
/// The custom property the shim moved `scroll-padding-bottom` to.
const PADDING_BOTTOM: &str = "--ohmy-scroll-padding-bottom";
/// The custom property the shim moved `scroll-padding-left` to.
const PADDING_LEFT: &str = "--ohmy-scroll-padding-left";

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

/// How much of a scrollport the snapport keeps clear on each side: the `scroll-padding` of a
/// scroll container.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Padding {
    /// Above the snapport.
    top: f32,
    /// Right of the snapport.
    right: f32,
    /// Below the snapport.
    bottom: f32,
    /// Left of the snapport.
    left: f32,
}

/// A computed length such as `12px`, in CSS pixels; anything else is 0.
fn px(value: &str) -> f32 {
    value
        .trim()
        .strip_suffix("px")
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(0.0)
}

/// The lengths of a computed length value, in CSS pixels.
fn lengths(value: &str) -> Vec<f32> {
    value.split_whitespace().map(px).collect()
}

/// The `scroll-padding` of a scroll container.
///
/// The shim moves the shorthand and the longhands to custom properties, so a container that
/// sets the shorthand and one that overrides a side of it are both read. The shorthand gives
/// one, two, three or four lengths: top, right, bottom and left.
fn padding(doc: &BaseDocument, node: NodeId) -> Padding {
    let shorthand = lengths(&doc.resolved_style_value(node, PADDING));
    let side = |index: usize| -> Option<f32> {
        match shorthand.len() {
            0 => None,
            1 => shorthand.first().copied(),
            2 => match index {
                0 | 2 => shorthand.first().copied(),
                _ => shorthand.get(1).copied(),
            },
            3 => match index {
                0 => shorthand.first().copied(),
                2 => shorthand.get(2).copied(),
                _ => shorthand.get(1).copied(),
            },
            _ => shorthand.get(index).copied(),
        }
    };
    let longhand = |name: &str| -> Option<f32> {
        let value = doc.resolved_style_value(node, name);
        (!value.trim().is_empty()).then(|| px(&value))
    };
    Padding {
        top: longhand(PADDING_TOP).or_else(|| side(0)).unwrap_or(0.0),
        right: longhand(PADDING_RIGHT).or_else(|| side(1)).unwrap_or(0.0),
        bottom: longhand(PADDING_BOTTOM).or_else(|| side(2)).unwrap_or(0.0),
        left: longhand(PADDING_LEFT).or_else(|| side(3)).unwrap_or(0.0),
    }
}

/// The snapport of a container: its scrollport less the `scroll-padding` on each side.
///
/// The snapport is in the coordinates of the container's content, so its origin says how far
/// it sits from the start of the scrollport.
fn snapport(scrollport: Rect, padding: Padding) -> Rect {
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
            ..
        } = node.kind
        {
            let Ok(id) = u32::try_from(index) else {
                continue;
            };
            let range = crate::domain::spatial::scroll_range(scrollport, content_size);
            frames.insert(node.node, (SpatialId(id), scrollport, range));
        }
    }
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
            snapport: snapport(*scrollport, padding(ctx.doc, element.id)),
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
