//! Where an overlay scrollbar's thumb goes for a scroll frame.

use super::geometry::Rect;
use super::spatial::{self, SpatialKind, SpatialNode};

/// The thickness of a scrollbar thumb, in CSS pixels.
pub const THICKNESS: f32 = 6.0;
/// The gap between the thumb and the scrollport's edge.
const INSET: f32 = 2.0;
/// The shortest thumb.
const MIN_LENGTH: f32 = 20.0;

/// The vertical and horizontal thumbs of every scroll frame whose content overflows, in root
/// coordinates after scrolling.
///
/// ```
/// use sparklemotion::domain::geometry::{Point, Px, Rect, Size};
/// use sparklemotion::domain::ids::NodeId;
/// use sparklemotion::domain::scrollbar::thumbs;
/// use sparklemotion::domain::spatial::{SpatialId, SpatialKind, SpatialNode};
///
/// let table = [
///     SpatialNode::root(NodeId(1), Rect::from_xywh(0.0, 0.0, 100.0, 100.0)),
///     SpatialNode {
///         parent: Some(SpatialId::ROOT),
///         node: NodeId(2),
///         kind: SpatialKind::Scroll {
///             scrollport: Rect::from_xywh(0.0, 0.0, 100.0, 100.0),
///             content_size: Size::new(Px(100.0), Px(400.0)),
///             offset: Point::new(Px(0.0), Px(300.0)),
///         },
///     },
/// ];
/// let thumbs = thumbs(&table);
/// assert_eq!(thumbs.len(), 1);
/// // A quarter of the track, at its end.
/// assert_eq!(thumbs[0].bottom(), Px(98.0));
/// ```
#[must_use]
pub fn thumbs(table: &[SpatialNode]) -> Vec<Rect> {
    let moved = spatial::offsets(table);
    let mut out = Vec::new();
    for node in table {
        let SpatialKind::Scroll {
            scrollport,
            content_size,
            offset,
        } = node.kind
        else {
            continue;
        };
        let shift = node
            .parent
            .and_then(|p| moved.get(usize::try_from(p.0).ok()?))
            .copied()
            .unwrap_or_default();
        let (x, y) = (
            scrollport.origin.x.0 + shift.x.0,
            scrollport.origin.y.0 + shift.y.0,
        );
        let (w, h) = (scrollport.size.width.0, scrollport.size.height.0);
        let range = spatial::scroll_range(scrollport, content_size);
        let thumb = |track: f32, content: f32, at: f32, max: f32| {
            let length = (track * track / content).clamp(MIN_LENGTH.min(track), track);
            let start = if max > 0.0 {
                at / max * (track - length)
            } else {
                0.0
            };
            (start, length)
        };
        if range.height.0 > 0.5 && h > 2.0 * INSET {
            let track = 2.0f32.mul_add(-INSET, h);
            let (start, length) = thumb(
                track,
                content_size.height.0 * track / h,
                offset.y.0,
                range.height.0,
            );
            out.push(Rect::from_xywh(
                x + w - THICKNESS - INSET,
                y + INSET + start,
                THICKNESS,
                length,
            ));
        }
        if range.width.0 > 0.5 && w > 2.0 * INSET {
            let track = 2.0f32.mul_add(-INSET, w);
            let (start, length) = thumb(
                track,
                content_size.width.0 * track / w,
                offset.x.0,
                range.width.0,
            );
            out.push(Rect::from_xywh(
                x + INSET + start,
                y + h - THICKNESS - INSET,
                length,
                THICKNESS,
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::geometry::{Point, Px, Size};
    use crate::domain::ids::NodeId;
    use crate::domain::spatial::SpatialId;

    fn frame(content: Size, offset: Point) -> [SpatialNode; 2] {
        [
            SpatialNode::root(NodeId(1), Rect::from_xywh(0.0, 0.0, 100.0, 100.0)),
            SpatialNode {
                parent: Some(SpatialId::ROOT),
                node: NodeId(2),
                kind: SpatialKind::Scroll {
                    scrollport: Rect::from_xywh(0.0, 0.0, 100.0, 100.0),
                    content_size: content,
                    offset,
                },
            },
        ]
    }

    #[test]
    fn content_that_fits_has_no_thumb() {
        assert_eq!(
            thumbs(&frame(Size::new(Px(100.0), Px(100.0)), Point::default())),
            Vec::new()
        );
    }

    #[test]
    fn the_thumb_starts_at_the_top_and_wide_content_gets_a_horizontal_one() {
        let got = thumbs(&frame(Size::new(Px(200.0), Px(400.0)), Point::default()));
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].origin.y, Px(2.0));
        assert_eq!(got[0].size.width, Px(THICKNESS));
        assert_eq!(got[1].size.height, Px(THICKNESS));
    }
}
