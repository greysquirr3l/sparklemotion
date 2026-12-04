//! Pixels from the tiny-skia rasteriser.

use super::draw::part;
use crate::adapters::primary::paint::RasterOutput;
use crate::domain::border::{BorderItem, BorderSide, BorderStyle};
use crate::domain::clip::{ClipShape, PopClipItem, PushClipItem};
use crate::domain::color::{ColorSpace, Rgba};
use crate::domain::fill::{ColorStop, ColorStops, Fill, FillItem, LinearGradient, Repeat};
use crate::domain::geometry::{CornerRadii, Px, Radius, Rect, RoundedRect};
use crate::domain::ids::NodeId;
use crate::domain::item::DisplayItem;
use crate::domain::resources::ImageData;
use crate::domain::stacking::{
    Filter, Opacity, PopStackingContextItem, PushStackingContextItem, Transform,
};
use crate::domain::transform::Affine2;

const LIMIT: u64 = 4096 * 4096;
const RED: Rgba = Rgba::srgb(1.0, 0.0, 0.0, 1.0);
const BLUE: Rgba = Rgba::srgb(0.0, 0.0, 1.0, 1.0);

fn fill(rect: Rect, color: Rgba) -> DisplayItem {
    DisplayItem::Fill(FillItem {
        node: NodeId(1),
        shape: RoundedRect::square(rect),
        fill: Fill::Solid(color),
    })
}

fn context(item: PushStackingContextItem, inside: Vec<DisplayItem>) -> Vec<DisplayItem> {
    let mut items = vec![DisplayItem::PushStackingContext(item)];
    items.extend(inside);
    items.push(DisplayItem::PopStackingContext(PopStackingContextItem {
        node: NodeId(1),
    }));
    items
}

fn draw(items: &[DisplayItem], scale: f32) -> RasterOutput {
    let Some(output) = part(items, scale, LIMIT) else {
        panic!("the part rasterises");
    };
    output
}

fn pixel(output: &RasterOutput, x: u32, y: u32) -> [u8; 4] {
    let ImageData::Rgba8 { width, pixels, .. } = &output.image else {
        panic!("rgba pixels");
    };
    let at = ((y * width + x) * 4) as usize;
    [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]]
}

fn size(output: &RasterOutput) -> (u32, u32) {
    let ImageData::Rgba8 { width, height, .. } = &output.image else {
        panic!("rgba pixels");
    };
    (*width, *height)
}

#[test]
fn a_fill_is_drawn_at_the_device_scale() {
    let output = draw(&[fill(Rect::from_xywh(10.0, 20.0, 4.0, 3.0), RED)], 2.0);
    assert_eq!(output.rect, Rect::from_xywh(10.0, 20.0, 4.0, 3.0));
    assert_eq!(size(&output), (8, 6));
    assert_eq!(pixel(&output, 0, 0), [255, 0, 0, 255]);
    assert_eq!(pixel(&output, 7, 5), [255, 0, 0, 255]);
}

#[test]
fn a_fractional_position_is_widened_to_whole_device_pixels() {
    let output = draw(&[fill(Rect::from_xywh(0.25, 0.5, 2.0, 2.0), RED)], 2.0);
    assert_eq!(output.rect, Rect::from_xywh(0.0, 0.5, 2.5, 2.0));
    assert_eq!(size(&output), (5, 4));
    // The first device column is half covered, so it is half transparent.
    let edge = pixel(&output, 0, 1)[3];
    assert!((100..160).contains(&edge), "edge alpha {edge}");
    assert_eq!(pixel(&output, 2, 1), [255, 0, 0, 255]);
}

#[test]
fn a_rounded_clip_cuts_the_corners() {
    let square = Rect::from_xywh(0.0, 0.0, 20.0, 20.0);
    let items = vec![
        DisplayItem::PushClip(PushClipItem {
            node: NodeId(1),
            shape: ClipShape::Rounded(RoundedRect::new(
                square,
                CornerRadii::uniform(Radius::circular(Px(10.0))),
            )),
            scroll: None,
        }),
        fill(square, RED),
        DisplayItem::PopClip(PopClipItem { node: NodeId(1) }),
    ];
    let output = draw(&items, 1.0);
    assert_eq!(pixel(&output, 0, 0)[3], 0, "the corner is outside the circle");
    assert_eq!(pixel(&output, 10, 10), [255, 0, 0, 255]);
    assert_eq!(pixel(&output, 10, 0)[3], 255, "the top edge meets the circle");
}

#[test]
fn group_opacity_fades_the_group_not_each_item() {
    let mut group = PushStackingContextItem::plain(NodeId(1), Rect::from_xywh(0.0, 0.0, 10.0, 10.0));
    group.opacity = Opacity::new(0.5);
    let items = context(
        group,
        vec![
            fill(Rect::from_xywh(0.0, 0.0, 10.0, 10.0), RED),
            fill(Rect::from_xywh(5.0, 0.0, 5.0, 10.0), BLUE),
        ],
    );
    let output = draw(&items, 1.0);
    let overlap = pixel(&output, 7, 5);
    // Faded item by item, the overlap would reach 75% alpha and show red through blue.
    assert!((126..=129).contains(&overlap[3]), "group alpha {}", overlap[3]);
    assert_eq!((overlap[0], overlap[2]), (0, 255));
}

#[test]
fn a_clip_outside_a_faded_group_is_applied_once() {
    let square = Rect::from_xywh(0.0, 0.0, 20.0, 20.0);
    let mut group = PushStackingContextItem::plain(NodeId(1), square);
    group.opacity = Opacity::new(0.5);
    let mut items = vec![DisplayItem::PushClip(PushClipItem {
        node: NodeId(1),
        shape: ClipShape::Rect(Rect::from_xywh(0.0, 0.0, 10.0, 20.0)),
        scroll: None,
    })];
    items.extend(context(group, vec![fill(square, RED)]));
    items.push(DisplayItem::PopClip(PopClipItem { node: NodeId(1) }));
    let output = draw(&items, 1.0);
    // Applied twice, the clip would leave the group's own edge at 25% alpha.
    assert!((126..=129).contains(&pixel(&output, 9, 5)[3]));
    assert_eq!(size(&output), (10, 20), "the clip bounds the raster");
}

#[test]
fn a_transform_moves_the_content() {
    let mut moved = PushStackingContextItem::plain(NodeId(1), Rect::from_xywh(0.0, 0.0, 4.0, 4.0));
    moved.transform = Transform::Affine(Affine2::translate(6.0, 0.0));
    let mut items = vec![fill(Rect::from_xywh(0.0, 0.0, 4.0, 4.0), BLUE)];
    items.extend(context(moved, vec![fill(Rect::from_xywh(0.0, 0.0, 4.0, 4.0), RED)]));
    let output = draw(&items, 1.0);
    assert_eq!(output.rect, Rect::from_xywh(0.0, 0.0, 10.0, 4.0));
    assert_eq!(pixel(&output, 1, 1), [0, 0, 255, 255]);
    assert_eq!(pixel(&output, 5, 1)[3], 0);
    assert_eq!(pixel(&output, 8, 1), [255, 0, 0, 255]);
}

#[test]
fn a_linear_gradient_runs_from_its_first_stop_to_its_last() {
    let Ok(stops) = ColorStops::new(vec![
        ColorStop {
            offset: 0.0,
            color: RED,
        },
        ColorStop {
            offset: 1.0,
            color: BLUE,
        },
    ]) else {
        panic!("ordered stops");
    };
    let gradient = DisplayItem::Fill(FillItem {
        node: NodeId(1),
        shape: RoundedRect::square(Rect::from_xywh(0.0, 0.0, 100.0, 1.0)),
        fill: Fill::Linear(LinearGradient {
            angle_degrees: 90.0,
            stops,
            space: ColorSpace::Srgb,
            repeat: Repeat::Clamp,
        }),
    });
    let output = draw(&[gradient], 1.0);
    let (left, right) = (pixel(&output, 0, 0), pixel(&output, 99, 0));
    assert!(left[0] > 250 && left[2] < 5, "left {left:?}");
    assert!(right[2] > 250 && right[0] < 5, "right {right:?}");
    let middle = pixel(&output, 50, 0);
    assert!((120..=135).contains(&middle[0]), "middle {middle:?}");
}

#[test]
fn per_side_border_colours_meet_at_the_mitre() {
    let side = |color| BorderSide {
        width: Px(4.0),
        style: BorderStyle::Solid,
        color,
    };
    let border = DisplayItem::Border(BorderItem {
        node: NodeId(1),
        shape: RoundedRect::new(
            Rect::from_xywh(0.0, 0.0, 40.0, 40.0),
            CornerRadii::uniform(Radius::circular(Px(8.0))),
        ),
        top: side(RED),
        right: side(BLUE),
        bottom: side(RED),
        left: side(BLUE),
    });
    let output = draw(&[border], 1.0);
    assert_eq!(pixel(&output, 20, 1), [255, 0, 0, 255], "top");
    assert_eq!(pixel(&output, 1, 20), [0, 0, 255, 255], "left");
    assert_eq!(pixel(&output, 20, 20)[3], 0, "the padding box is empty");
    assert_eq!(pixel(&output, 0, 0)[3], 0, "the rounded corner is cut");
}

#[test]
fn a_part_with_effects_not_drawn_yet_is_refused() {
    let mut blurred = PushStackingContextItem::plain(NodeId(1), Rect::from_xywh(0.0, 0.0, 4.0, 4.0));
    blurred.filters = vec![Filter::Blur(Px(2.0))];
    let items = context(blurred, vec![fill(Rect::from_xywh(0.0, 0.0, 4.0, 4.0), RED)]);
    assert!(part(&items, 1.0, LIMIT).is_none());
}

#[test]
fn the_port_rasterises_the_requested_part() {
    use crate::adapters::primary::paint::{RasterKey, RasterPort, RasterRequest};
    use crate::domain::classifier::RasterReason;
    use crate::domain::display_list::DisplayList;
    use crate::domain::geometry::Scale;
    use crate::domain::resources::ResourceTable;

    let square = Rect::from_xywh(3.0, 4.0, 5.0, 6.0);
    let items = vec![fill(square, BLUE)];
    let resources = ResourceTable::new();
    let reason = RasterReason::GroupOpacity;
    let key = RasterKey::new(&items, &resources, square.origin, Scale::IDENTITY, reason);
    let Ok(list) = DisplayList::new(items) else {
        panic!("a balanced list");
    };
    let request = RasterRequest {
        items: &list,
        resources: &resources,
        reason,
        bounds: square,
        scale: Scale::IDENTITY,
        key,
    };
    let Some(output) = super::TinySkiaRasterizer::new().rasterize(&request) else {
        panic!("pixels");
    };
    assert_eq!(output.rect, square);
    assert_eq!(pixel(&output, 4, 5), [0, 0, 255, 255]);
}

#[test]
fn a_raster_over_the_pixel_budget_is_refused() {
    let items = [fill(Rect::from_xywh(0.0, 0.0, 100.0, 100.0), RED)];
    assert!(part(&items, 1.0, 99 * 99).is_none());
    assert!(part(&items, 1.0, 100 * 100).is_some());
    assert!(part(&items, f32::NAN, LIMIT).is_none());
}
