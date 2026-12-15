//! Pixels from the tiny-skia rasteriser.

use crate::adapters::primary::paint::RasterOutput;
use crate::domain::border::{BorderItem, BorderSide, BorderStyle};
use crate::domain::clip::{ClipShape, PopClipItem, PushClipItem};
use crate::domain::color::{ColorSpace, Rgba};
use crate::domain::fill::{ColorStop, ColorStops, Fill, FillItem, LinearGradient, Repeat};
use crate::domain::geometry::{CornerRadii, Px, Radius, Rect, RoundedRect};
use crate::domain::ids::NodeId;
use crate::domain::item::DisplayItem;
use crate::domain::resources::ImageData;
use crate::domain::resources::{Resource, ResourceTable};
use crate::domain::stacking::{
    Filter, Opacity, PopStackingContextItem, PushStackingContextItem, Transform,
};
use crate::domain::stacking::{Mask, MaskMode, MaskSource};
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

fn part(items: &[DisplayItem], scale: f32, max_pixels: u64) -> Option<RasterOutput> {
    super::draw::part(items, &ResourceTable::new(), scale, max_pixels)
}

fn draw(items: &[DisplayItem], scale: f32) -> RasterOutput {
    let Some(output) = part(items, scale, LIMIT) else {
        panic!("the part rasterises");
    };
    output
}

fn pixel(output: &RasterOutput, x: u32, y: u32) -> [u8; 4] {
    let ImageData::Rgba8 {
        width,
        pixels,
        height: _,
    } = &output.image
    else {
        panic!("rgba pixels");
    };
    let at = ((y * width + x) * 4) as usize;
    [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]]
}

fn size(output: &RasterOutput) -> (u32, u32) {
    let ImageData::Rgba8 {
        width,
        height,
        pixels: _,
    } = &output.image
    else {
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
        }),
        fill(square, RED),
        DisplayItem::PopClip(PopClipItem { node: NodeId(1) }),
    ];
    let output = draw(&items, 1.0);
    assert_eq!(
        pixel(&output, 0, 0)[3],
        0,
        "the corner is outside the circle"
    );
    assert_eq!(pixel(&output, 10, 10), [255, 0, 0, 255]);
    assert_eq!(
        pixel(&output, 10, 0)[3],
        255,
        "the top edge meets the circle"
    );
}

#[test]
fn group_opacity_fades_the_group_not_each_item() {
    let mut group =
        PushStackingContextItem::plain(NodeId(1), Rect::from_xywh(0.0, 0.0, 10.0, 10.0));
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
    assert!(
        (126..=129).contains(&overlap[3]),
        "group alpha {}",
        overlap[3]
    );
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
    items.extend(context(
        moved,
        vec![fill(Rect::from_xywh(0.0, 0.0, 4.0, 4.0), RED)],
    ));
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

/// A 40x40 square border, 6px wide on every side, in one style and `#888888`.
fn styled_border(style: BorderStyle) -> RasterOutput {
    let grey = Rgba::srgb(136.0 / 255.0, 136.0 / 255.0, 136.0 / 255.0, 1.0);
    let side = BorderSide {
        width: Px(6.0),
        style,
        color: grey,
    };
    let border = DisplayItem::Border(BorderItem {
        node: NodeId(1),
        shape: RoundedRect::square(Rect::from_xywh(0.0, 0.0, 40.0, 40.0)),
        top: side,
        right: side,
        bottom: side,
        left: side,
    });
    draw(&[border], 1.0)
}

#[test]
fn double_borders_are_two_lines_with_a_gap() {
    let output = styled_border(BorderStyle::Double);
    assert_eq!(pixel(&output, 20, 0), [136, 136, 136, 255], "outer line");
    assert_eq!(pixel(&output, 20, 2)[3], 0, "the gap between the lines");
    assert_eq!(pixel(&output, 20, 5), [136, 136, 136, 255], "inner line");
}

#[test]
fn three_d_border_styles_are_shaded_as_chrome_shades_them() {
    // `#888` darkens to `#343434` and lightens to `#dddddd`, the values Chrome draws.
    let (dark, light) = ([52, 52, 52, 255], [221, 221, 221, 255]);
    let inset = styled_border(BorderStyle::Inset);
    assert_eq!(pixel(&inset, 20, 1), dark, "inset top");
    assert_eq!(pixel(&inset, 20, 38), light, "inset bottom");
    let outset = styled_border(BorderStyle::Outset);
    assert_eq!(pixel(&outset, 1, 20), light, "outset left");
    assert_eq!(pixel(&outset, 38, 20), dark, "outset right");
    let groove = styled_border(BorderStyle::Groove);
    assert_eq!(pixel(&groove, 20, 1), dark, "groove top, outer half");
    assert_eq!(pixel(&groove, 20, 4), light, "groove top, inner half");
    let ridge = styled_border(BorderStyle::Ridge);
    assert_eq!(pixel(&ridge, 20, 1), light, "ridge top, outer half");
    assert_eq!(pixel(&ridge, 20, 38), dark, "ridge bottom, outer half");
}

#[test]
fn dotted_borders_leave_gaps_between_round_dots() {
    let output = styled_border(BorderStyle::Dotted);
    let along_top: Vec<u8> = (0..40).map(|x| pixel(&output, x, 3)[3]).collect();
    let covered = along_top.iter().filter(|a| **a > 200).count();
    let empty = along_top.iter().filter(|a| **a < 20).count();
    assert!(
        covered > 5 && empty > 5,
        "dots and gaps along the top: {along_top:?}"
    );
    assert_eq!(pixel(&output, 20, 20)[3], 0, "the padding box is empty");
}

fn filtered(filters: Vec<Filter>, rect: Rect, color: Rgba) -> Vec<DisplayItem> {
    let mut group = PushStackingContextItem::plain(NodeId(1), rect);
    group.filters = filters;
    context(group, vec![fill(rect, color)])
}

#[test]
fn a_part_with_effects_not_drawn_yet_is_refused() {
    let square = Rect::from_xywh(0.0, 0.0, 4.0, 4.0);
    let mut masked = PushStackingContextItem::plain(NodeId(1), square);
    masked.backdrop_filters = vec![Filter::Blur(Px(2.0))];
    assert!(part(&context(masked, vec![fill(square, RED)]), 1.0, LIMIT).is_none());

    let mut skewed = PushStackingContextItem::plain(NodeId(1), square);
    skewed.transform = Transform::Affine(Affine2 {
        c: 0.5,
        ..Affine2::IDENTITY
    });
    skewed.filters = vec![Filter::Blur(Px(1.0))];
    assert!(
        part(&context(skewed, vec![fill(square, RED)]), 1.0, LIMIT).is_none(),
        "a round blur cannot follow a skew"
    );
}

#[test]
fn colour_filters_run_on_straight_colour_in_order() {
    let square = Rect::from_xywh(0.0, 0.0, 4.0, 4.0);
    let grey = draw(&filtered(vec![Filter::Grayscale(1.0)], square, RED), 1.0);
    assert_eq!(pixel(&grey, 1, 1), [54, 54, 54, 255]);

    // invert then fade: the fade must not darken the inverted colour.
    let items = filtered(vec![Filter::Invert(1.0), Filter::Opacity(0.5)], square, RED);
    let faded = pixel(&draw(&items, 1.0), 1, 1);
    assert_eq!((faded[0], faded[1], faded[2]), (0, 255, 255));
    assert!((127..=128).contains(&faded[3]));

    let dim = draw(&filtered(vec![Filter::Brightness(0.5)], square, RED), 1.0);
    assert_eq!(pixel(&dim, 1, 1), [128, 0, 0, 255]);
}

#[test]
fn a_blur_spreads_symmetrically_and_reaches_the_grown_area() {
    let square = Rect::from_xywh(0.0, 0.0, 20.0, 20.0);
    let output = draw(&filtered(vec![Filter::Blur(Px(4.0))], square, RED), 1.0);
    // The raster grows by three deviations on each side.
    assert_eq!(output.rect, Rect::from_xywh(-12.0, -12.0, 44.0, 44.0));
    let alpha = |x: u32, y: u32| i32::from(pixel(&output, x, y)[3]);
    // 2.5 deviations from every edge, a gaussian keeps about 97.5% (249).
    assert!(
        (245..=255).contains(&alpha(22, 22)),
        "middle alpha {}",
        alpha(22, 22)
    );
    assert_eq!(alpha(0, 22), 0, "nothing reaches three deviations out");
    // The square's edges sit at 12 and 32: half coverage there, the same on both sides.
    assert!(
        (110..=145).contains(&alpha(12, 22)),
        "edge alpha {}",
        alpha(12, 22)
    );
    assert!(
        (alpha(11, 22) - alpha(32, 22)).abs() <= 2,
        "left and right edges match"
    );
    assert_eq!(
        pixel(&output, 12, 22)[0],
        255,
        "colour does not darken at the edge"
    );
}

#[test]
fn a_blur_scales_with_the_device_and_the_transform() {
    let square = Rect::from_xywh(0.0, 0.0, 20.0, 20.0);
    let at_2x = draw(&filtered(vec![Filter::Blur(Px(4.0))], square, RED), 2.0);
    let mut grown = PushStackingContextItem::plain(NodeId(1), square);
    grown.transform = Transform::Affine(Affine2::scale(2.0, 2.0));
    let scaled = draw(
        &context(grown, filtered(vec![Filter::Blur(Px(4.0))], square, RED)),
        1.0,
    );
    // Both are the same picture: twice the size, twice the spread.
    assert_eq!(size(&at_2x), size(&scaled));
    for x in [0, 16, 24, 30, 44] {
        let (a, b) = (pixel(&at_2x, x, 44)[3], pixel(&scaled, x, 44)[3]);
        assert!(a.abs_diff(b) <= 2, "x {x}: {a} vs {b}");
    }
}

#[test]
fn a_drop_shadow_is_a_tinted_copy_under_the_content() {
    let square = Rect::from_xywh(0.0, 0.0, 10.0, 10.0);
    let shadow = Filter::DropShadow {
        offset_x: Px(5.0),
        offset_y: Px(0.0),
        blur: Px(0.0),
        color: BLUE,
    };
    let output = draw(&filtered(vec![shadow], square, RED), 1.0);
    assert_eq!(output.rect, Rect::from_xywh(0.0, 0.0, 15.0, 10.0));
    assert_eq!(
        pixel(&output, 7, 5),
        [255, 0, 0, 255],
        "the content covers its shadow"
    );
    assert_eq!(
        pixel(&output, 12, 5),
        [0, 0, 255, 255],
        "the shadow shows past it"
    );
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

fn masked(mask: Mask, rect: Rect, resources: &ResourceTable) -> RasterOutput {
    let mut group = PushStackingContextItem::plain(NodeId(1), rect);
    group.mask = Some(mask);
    let items = context(group, vec![fill(rect, RED)]);
    let Some(output) = super::draw::part(&items, resources, 1.0, LIMIT) else {
        panic!("the part rasterises");
    };
    output
}

#[test]
fn a_gradient_mask_fades_the_content_by_its_alpha() {
    let rect = Rect::from_xywh(0.0, 0.0, 100.0, 1.0);
    let fade = Fill::two_stop_linear(90.0, Rgba::TRANSPARENT, Rgba::BLACK);
    let mask = Mask {
        source: MaskSource::Gradient(fade),
        rect,
        mode: MaskMode::Alpha,
    };
    let output = masked(mask, rect, &ResourceTable::new());
    assert!(pixel(&output, 0, 0)[3] < 5);
    assert!(pixel(&output, 99, 0)[3] > 250);
    let middle = pixel(&output, 50, 0);
    assert!((120..=135).contains(&middle[3]), "middle {middle:?}");
    assert_eq!(middle[0], 255, "the mask fades, it does not darken");
}

#[test]
fn a_luminance_mask_reads_brightness_and_hides_outside_its_area() {
    let rect = Rect::from_xywh(0.0, 0.0, 10.0, 10.0);
    let luminance = |color: Rgba, area: Rect| Mask {
        source: MaskSource::Gradient(Fill::Solid(color)),
        rect: area,
        mode: MaskMode::Luminance,
    };
    let white = masked(
        luminance(Rgba::srgb(1.0, 1.0, 1.0, 1.0), rect),
        rect,
        &ResourceTable::new(),
    );
    assert_eq!(pixel(&white, 5, 5), [255, 0, 0, 255]);
    let black = masked(luminance(Rgba::BLACK, rect), rect, &ResourceTable::new());
    assert_eq!(pixel(&black, 5, 5)[3], 0, "black has no luminance");
    let half = Rect::from_xywh(0.0, 0.0, 5.0, 10.0);
    let clipped = masked(
        luminance(Rgba::srgb(1.0, 1.0, 1.0, 1.0), half),
        rect,
        &ResourceTable::new(),
    );
    assert_eq!(pixel(&clipped, 2, 5)[3], 255);
    assert_eq!(
        pixel(&clipped, 7, 5)[3],
        0,
        "outside the mask area nothing shows"
    );
}

#[test]
fn an_image_mask_is_stretched_over_its_area_and_a_missing_one_hides_everything() {
    let rect = Rect::from_xywh(0.0, 0.0, 10.0, 4.0);
    let mut resources = ResourceTable::new();
    let Ok(halves) = ImageData::rgba8(2, 1, vec![0, 0, 0, 255, 0, 0, 0, 0].into()) else {
        panic!("valid pixels");
    };
    let id = resources.insert(Resource::Image(halves));
    let image = |id| Mask {
        source: MaskSource::Image(id),
        rect,
        mode: MaskMode::Alpha,
    };
    let output = masked(image(id), rect, &resources);
    assert_eq!(pixel(&output, 1, 2)[3], 255, "the opaque half shows");
    assert_eq!(pixel(&output, 8, 2)[3], 0, "the transparent half hides");

    let missing = masked(image(crate::domain::ids::ResourceId(99)), rect, &resources);
    assert_eq!(pixel(&missing, 1, 2)[3], 0);
}

fn blended(mode: crate::domain::stacking::BlendMode, rect: Rect, color: Rgba) -> Vec<DisplayItem> {
    let mut group = PushStackingContextItem::plain(NodeId(2), rect);
    group.blend_mode = mode;
    context(group, vec![fill(rect, color)])
}

#[test]
fn a_blend_mode_mixes_with_what_its_group_painted_before_it() {
    use crate::domain::stacking::BlendMode;
    let square = Rect::from_xywh(0.0, 0.0, 10.0, 10.0);
    let yellow = Rgba::srgb(1.0, 1.0, 0.0, 1.0);
    let cyan = Rgba::srgb(0.0, 1.0, 1.0, 1.0);
    let mut inside = vec![fill(square, yellow)];
    inside.extend(blended(BlendMode::Multiply, square, cyan));
    let items = context(PushStackingContextItem::plain(NodeId(1), square), inside);
    assert_eq!(pixel(&draw(&items, 1.0), 5, 5), [0, 255, 0, 255]);
}

#[test]
fn a_blend_sees_only_its_own_group() {
    use crate::domain::stacking::BlendMode;
    let square = Rect::from_xywh(0.0, 0.0, 10.0, 10.0);
    let white = Rgba::srgb(1.0, 1.0, 1.0, 1.0);
    // The inner context isolates: its blend has nothing behind it, so white stays white.
    let inner = context(
        PushStackingContextItem::plain(NodeId(3), square),
        blended(BlendMode::Difference, square, white),
    );
    let mut outer = vec![fill(square, RED)];
    outer.extend(inner);
    let items = context(PushStackingContextItem::plain(NodeId(1), square), outer);
    assert_eq!(pixel(&draw(&items, 1.0), 5, 5), [255, 255, 255, 255]);
}

#[test]
fn a_blend_or_backdrop_filter_with_its_backdrop_outside_the_part_is_refused() {
    use crate::domain::stacking::BlendMode;
    let square = Rect::from_xywh(0.0, 0.0, 10.0, 10.0);
    assert!(part(&blended(BlendMode::Screen, square, RED), 1.0, LIMIT).is_none());

    let mut frosted = PushStackingContextItem::plain(NodeId(2), square);
    frosted.backdrop_filters = vec![Filter::Grayscale(1.0)];
    // A plain context is not a backdrop root, so the backdrop is still outside.
    let items = context(
        PushStackingContextItem::plain(NodeId(1), square),
        context(frosted, vec![fill(square, RED)]),
    );
    assert!(part(&items, 1.0, LIMIT).is_none());
}

#[test]
fn a_backdrop_filter_filters_what_is_behind_its_border_box() {
    let wide = Rect::from_xywh(0.0, 0.0, 20.0, 4.0);
    let mut frosted =
        PushStackingContextItem::plain(NodeId(2), Rect::from_xywh(5.0, 0.0, 10.0, 4.0));
    frosted.backdrop_filters = vec![Filter::Grayscale(1.0)];
    let mut root = PushStackingContextItem::plain(NodeId(1), wide);
    // Faded a hair, which makes it a backdrop root.
    root.opacity = Opacity::new(0.999);
    let mut inside = vec![
        fill(Rect::from_xywh(0.0, 0.0, 10.0, 4.0), RED),
        fill(Rect::from_xywh(10.0, 0.0, 10.0, 4.0), BLUE),
    ];
    inside.extend(context(frosted, Vec::new()));
    let output = draw(&context(root, inside), 1.0);
    let rgb = |x: u32| {
        let [r, g, b, _] = pixel(&output, x, 2);
        [r, g, b]
    };
    assert_eq!(rgb(2), [255, 0, 0], "left of the box is untouched");
    assert_eq!(rgb(7), [54, 54, 54], "red behind the box turns grey");
    assert_eq!(rgb(12), [18, 18, 18], "blue behind the box turns grey");
    assert_eq!(rgb(17), [0, 0, 255], "right of the box is untouched");
}

mod text {
    use super::{BLUE, LIMIT, RED};
    use crate::adapters::primary::paint::RasterOutput;
    use crate::domain::color::Rgba;
    use crate::domain::font::FontSynthesis;
    use crate::domain::geometry::{Point, Px};
    use crate::domain::ids::{GlyphId, NodeId, ResourceId};
    use crate::domain::item::DisplayItem;
    use crate::domain::resources::{FontData, ImageData, Resource, ResourceTable};
    use crate::domain::shadow::TextShadow;
    use crate::domain::text::{
        DecorationLine, DecorationStyle, GlyphRunItem, PositionedGlyph, TextDecoration,
    };

    /// A run of one box glyph at size 50 with its baseline at (10, 40). The box covers x
    /// 15..35 and y 5..40 (100..500 and 0..700 units at 0.05 px per unit).
    fn run(font: ResourceId) -> GlyphRunItem {
        GlyphRunItem {
            node: NodeId(1),
            font,
            synthesis: FontSynthesis::NONE,
            variations: std::sync::Arc::from([]),
            size: Px(50.0),
            origin: Point::new(Px(10.0), Px(40.0)),
            glyphs: vec![PositionedGlyph {
                id: GlyphId(34),
                x: Px(0.0),
                y: Px(0.0),
            }],
            color: RED,
            decorations: Vec::new(),
            shadows: std::sync::Arc::from([]),
        }
    }

    fn fonts(color: bool) -> (ResourceTable, ResourceId) {
        let bytes = crate::adapters::secondary::test_font::ttf_boxes("Sparklemotion Box");
        let Ok(mut face) = FontData::new(bytes.into(), 0) else {
            panic!("a font");
        };
        face.is_color = color;
        let mut table = ResourceTable::new();
        let id = table.insert(Resource::Font(face));
        (table, id)
    }

    fn draw(run: GlyphRunItem, table: &ResourceTable) -> RasterOutput {
        let items = [DisplayItem::GlyphRun(run)];
        let Some(output) = super::super::draw::part(&items, table, 1.0, LIMIT) else {
            panic!("the run rasterises");
        };
        output
    }

    /// Ink drawn by "Hamburgefonstiv" in macOS's San Francisco (`system-ui`) at a weight,
    /// or `None` on a machine without the font.
    #[cfg(target_os = "macos")]
    fn san_francisco_ink(weight: f32) -> Option<u64> {
        use skrifa::MetadataProvider as _;
        let bytes = std::fs::read("/System/Library/Fonts/SFNS.ttf").ok()?;
        let Ok(face) = skrifa::FontRef::new(&bytes) else {
            panic!("SFNS.ttf parses");
        };
        let charmap = face.charmap();
        let glyphs = "Hamburgefonstiv"
            .chars()
            .zip(0_u16..)
            .map(|(c, i)| {
                let Some(id) = charmap.map(c) else {
                    panic!("SF maps {c}");
                };
                PositionedGlyph {
                    id: GlyphId(id.to_u32()),
                    x: Px(f32::from(i) * 12.0),
                    y: Px(0.0),
                }
            })
            .collect();
        let Ok(font) = FontData::new(bytes.clone().into(), 0) else {
            panic!("a font");
        };
        let mut table = ResourceTable::new();
        let id = table.insert(Resource::Font(font));
        let mut run = run(id);
        run.size = Px(20.0);
        run.glyphs = glyphs;
        run.variations = std::sync::Arc::from([crate::domain::font::FontVariation {
            tag: crate::domain::font::FontTag::WEIGHT,
            value: weight,
        }]);
        let output = draw(run, &table);
        let ImageData::Rgba8 {
            pixels,
            width: _,
            height: _,
        } = &output.image
        else {
            panic!("rgba pixels");
        };
        Some(
            pixels
                .chunks(4)
                .filter_map(|p| p.get(3))
                .map(|a| u64::from(*a))
                .sum(),
        )
    }

    /// ttf-parser 0.25 read no outlines from SFNS.ttf, so every `system-ui` run in a
    /// rasterised part drew as blank space.
    #[cfg(target_os = "macos")]
    #[test]
    fn san_francisco_draws_and_its_weight_axis_is_applied() {
        let (Some(regular), Some(heavy)) = (san_francisco_ink(400.0), san_francisco_ink(800.0))
        else {
            return;
        };
        assert!(regular > 0, "SF text draws ink");
        assert!(
            heavy > regular + regular / 5,
            "wght 800 draws heavier than 400: {heavy} vs {regular}"
        );
    }

    /// The pixel under a document point.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "test points lie inside the raster, a few dozen pixels from its corner"
    )]
    fn at(output: &RasterOutput, x: f32, y: f32) -> [u8; 4] {
        let ImageData::Rgba8 {
            width,
            pixels,
            height: _,
        } = &output.image
        else {
            panic!("rgba pixels");
        };
        let col = (x - output.rect.origin.x.get()).floor() as u32;
        let row = (y - output.rect.origin.y.get()).floor() as u32;
        let i = ((row * width + col) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    }

    #[test]
    fn a_glyph_is_filled_from_its_outline() {
        let (table, font) = fonts(false);
        let output = draw(run(font), &table);
        assert_eq!(at(&output, 25.5, 20.5), [255, 0, 0, 255]);
        assert_eq!(at(&output, 12.5, 20.5)[3], 0, "left of the box");
        assert_eq!(at(&output, 25.5, 2.5)[3], 0, "above the box");
        assert_eq!(at(&output, 25.5, 42.5)[3], 0, "below the baseline");
    }

    #[test]
    fn a_background_clipped_to_text_shows_only_inside_the_glyphs() {
        use crate::domain::clip::{ClipShape, PopClipItem, PushClipItem, TextClip};
        use crate::domain::fill::{Fill, FillItem};
        use crate::domain::geometry::{Rect, RoundedRect};
        let (table, font) = fonts(false);
        // The box glyph covers x 15..35 and y 5..40; the background covers 0..60 by 0..50.
        let area = Rect::from_xywh(0.0, 0.0, 60.0, 50.0);
        let items = [
            DisplayItem::PushClip(PushClipItem {
                node: NodeId(1),
                shape: ClipShape::Text(TextClip {
                    runs: std::sync::Arc::from([run(font)]),
                    bounds: area,
                }),
            }),
            DisplayItem::Fill(FillItem {
                node: NodeId(1),
                shape: RoundedRect::square(area),
                fill: Fill::Solid(BLUE),
            }),
            DisplayItem::PopClip(PopClipItem { node: NodeId(1) }),
        ];
        let Some(output) = super::super::draw::part(&items, &table, 1.0, LIMIT) else {
            panic!("the clipped background rasterises");
        };
        assert_eq!(
            at(&output, 25.5, 20.5),
            [0, 0, 255, 255],
            "inside the glyph"
        );
        assert_eq!(at(&output, 5.5, 20.5)[3], 0, "left of the glyph");
        assert_eq!(at(&output, 25.5, 45.5)[3], 0, "below the baseline");
    }

    #[test]
    fn synthetic_italic_leans_and_synthetic_bold_thickens() {
        let (table, font) = fonts(false);
        let mut leaning = run(font);
        leaning.synthesis = FontSynthesis {
            embolden: false,
            skew_degrees: Some(20.0),
        };
        let output = draw(leaning, &table);
        // Near the top the box has moved right by about tan 20 x 33 = 12 px.
        assert_eq!(
            at(&output, 17.5, 7.5)[3],
            0,
            "the top-left corner has moved away"
        );
        assert_eq!(
            at(&output, 40.5, 7.5)[3],
            255,
            "and reached past the upright box"
        );
        assert_eq!(at(&output, 17.5, 38.5)[3], 255, "the baseline stays put");

        let mut heavy = run(font);
        heavy.synthesis = FontSynthesis {
            embolden: true,
            skew_degrees: None,
        };
        let plain = draw(run(font), &table);
        let bold = draw(heavy, &table);
        assert_eq!(at(&plain, 35.5, 20.5)[3], 0);
        assert!(
            at(&bold, 35.5, 20.5)[3] > 100,
            "the stroke grows the box by about 0.8 px"
        );
    }

    #[test]
    fn shadows_sit_under_the_text_and_the_first_listed_on_top() {
        let (table, font) = fonts(false);
        let shadow = |x: f32, color: Rgba| TextShadow {
            offset_x: Px(x),
            offset_y: Px(0.0),
            blur: Px(0.0),
            color,
        };
        let green = Rgba::srgb(0.0, 1.0, 0.0, 1.0);
        let mut shadowed = run(font);
        shadowed.shadows = std::sync::Arc::from([shadow(10.0, BLUE), shadow(15.0, green)]);
        let output = draw(shadowed, &table);
        assert_eq!(
            at(&output, 20.5, 20.5),
            [255, 0, 0, 255],
            "the text is on top"
        );
        assert_eq!(
            at(&output, 40.5, 20.5),
            [0, 0, 255, 255],
            "the first shadow over the second"
        );
        assert_eq!(
            at(&output, 48.5, 20.5),
            [0, 255, 0, 255],
            "the second shows past it"
        );
    }

    #[test]
    fn a_blurred_shadow_spreads_past_the_glyph() {
        let (table, font) = fonts(false);
        let mut soft = run(font);
        soft.shadows = std::sync::Arc::from([TextShadow {
            offset_x: Px(0.0),
            offset_y: Px(0.0),
            blur: Px(8.0),
            color: BLUE,
        }]);
        let output = draw(soft, &table);
        let edge = at(&output, 36.5, 20.5);
        assert!(
            edge[3] > 40 && edge[2] == 255 && edge[0] == 0,
            "blue haze beside the box {edge:?}"
        );
        assert!(
            at(&output, 47.5, 20.5)[3] < 5,
            "gone by three deviations out (12 px)"
        );
        assert_eq!(at(&output, 25.5, 20.5), [255, 0, 0, 255]);
    }

    #[test]
    fn decorations_go_under_the_glyphs_and_line_through_over_them() {
        let (table, font) = fonts(false);
        let line = |line, offset: f32| TextDecoration {
            line,
            style: DecorationStyle::Solid,
            color: BLUE,
            thickness: Px(2.0),
            offset: Px(offset),
            start: Px(0.0),
            length: Px(30.0),
        };
        let mut decorated = run(font);
        decorated.decorations = vec![
            line(DecorationLine::Underline, -20.0),
            line(DecorationLine::LineThrough, -10.0),
        ];
        let output = draw(decorated, &table);
        assert_eq!(
            at(&output, 25.5, 20.5),
            [255, 0, 0, 255],
            "the underline is hidden by the glyph"
        );
        assert_eq!(
            at(&output, 12.5, 20.5),
            [0, 0, 255, 255],
            "and shows beside it"
        );
        assert_eq!(
            at(&output, 25.5, 30.5),
            [0, 0, 255, 255],
            "the line-through crosses the glyph"
        );
    }

    #[test]
    fn colour_fonts_and_missing_fonts_are_refused() {
        let (colour, font) = fonts(true);
        let items = [DisplayItem::GlyphRun(run(font))];
        assert!(super::super::draw::part(&items, &colour, 1.0, LIMIT).is_none());
        let empty = ResourceTable::new();
        assert!(super::super::draw::part(&items, &empty, 1.0, LIMIT).is_none());
    }
}

fn perspective(
    m: crate::domain::transform::Matrix3d,
    inside: Vec<DisplayItem>,
) -> Vec<DisplayItem> {
    let mut deep =
        PushStackingContextItem::plain(NodeId(1), Rect::from_xywh(0.0, 0.0, 100.0, 100.0));
    deep.transform = Transform::Matrix(m);
    context(deep, inside)
}

#[test]
fn a_perspective_that_leaves_the_plane_alone_draws_the_flat_picture() {
    use crate::domain::transform::Matrix3d;
    // perspective(100px) alone: w = 1 - z / 100, and z is 0 on the page.
    let mut m = Matrix3d::IDENTITY;
    m.columns[2][3] = -0.01;
    let square = Rect::from_xywh(10.0, 10.0, 30.0, 30.0);
    let flat = draw(&[fill(square, RED)], 1.0);
    let deep = draw(&perspective(m, vec![fill(square, RED)]), 1.0);
    assert_eq!(deep.rect, flat.rect);
    for (x, y) in [(0, 0), (15, 15), (29, 29), (29, 0)] {
        assert_eq!(pixel(&deep, x, y), pixel(&flat, x, y), "({x}, {y})");
    }
}

#[test]
fn perspective_shrinks_what_is_further_away() {
    use crate::domain::transform::Matrix3d;
    // w = 1 + x / 250: the right edge of a 100 px square is 1.4 times as far, so it lands at
    // x 71.4 and spans y 0..71.4, while the left edge stays full height.
    let mut m = Matrix3d::IDENTITY;
    m.columns[0][3] = 0.004;
    let square = Rect::from_xywh(0.0, 0.0, 100.0, 100.0);
    let output = draw(&perspective(m, vec![fill(square, RED)]), 1.0);
    assert_eq!(output.rect, Rect::from_xywh(0.0, 0.0, 72.0, 100.0));
    assert_eq!(
        pixel(&output, 2, 95),
        [255, 0, 0, 255],
        "the near edge keeps its height"
    );
    assert_eq!(
        pixel(&output, 65, 30),
        [255, 0, 0, 255],
        "the far side is still drawn"
    );
    assert_eq!(pixel(&output, 65, 95)[3], 0, "but shorter");
}

#[test]
fn content_a_transform_puts_behind_the_viewer_is_refused() {
    use crate::domain::transform::Matrix3d;
    // w = 1 - x / 50 turns negative across the square.
    let mut m = Matrix3d::IDENTITY;
    m.columns[0][3] = -0.02;
    let square = Rect::from_xywh(0.0, 0.0, 100.0, 100.0);
    assert!(part(&perspective(m, vec![fill(square, RED)]), 1.0, LIMIT).is_none());
}

/// The pixel under a document point, for rasters whose corner is not at the origin.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "test points lie inside the raster, a few dozen pixels from its corner"
)]
fn at(output: &RasterOutput, x: f32, y: f32) -> [u8; 4] {
    let col = (x - output.rect.origin.x.get()).floor() as u32;
    let row = (y - output.rect.origin.y.get()).floor() as u32;
    pixel(output, col, row)
}

mod boxes {
    use super::{BLUE, RED, at, draw};
    use crate::domain::color::Rgba;
    use crate::domain::geometry::{CornerRadii, Px, Radius, Rect, RoundedRect};
    use crate::domain::ids::NodeId;
    use crate::domain::item::DisplayItem;
    use crate::domain::shadow::{BoxShadowItem, ShadowKind, ShadowLayer};

    fn layer(kind: ShadowKind, x: f32, blur: f32, spread: f32, color: Rgba) -> ShadowLayer {
        ShadowLayer {
            kind,
            offset_x: Px(x),
            offset_y: Px(0.0),
            blur: Px(blur),
            spread: Px(spread),
            color,
        }
    }

    fn shadows(layers: Vec<ShadowLayer>) -> DisplayItem {
        DisplayItem::BoxShadow(BoxShadowItem {
            node: NodeId(1),
            shape: RoundedRect::square(Rect::from_xywh(0.0, 0.0, 20.0, 20.0)),
            layers,
        })
    }

    #[test]
    fn an_outset_shadow_shows_only_outside_its_box() {
        let output = draw(
            &[shadows(vec![layer(
                ShadowKind::Outset,
                10.0,
                0.0,
                0.0,
                BLUE,
            )])],
            1.0,
        );
        assert_eq!(at(&output, 25.5, 10.5), [0, 0, 255, 255], "past the box");
        assert_eq!(
            at(&output, 15.5, 10.5)[3],
            0,
            "under the box it is cut away"
        );
        assert_eq!(at(&output, -5.5, 10.5)[3], 0, "the offset moved it right");
    }

    #[test]
    fn spread_grows_the_shadow_and_blur_softens_it() {
        let spread = draw(
            &[shadows(vec![layer(
                ShadowKind::Outset,
                0.0,
                0.0,
                5.0,
                BLUE,
            )])],
            1.0,
        );
        assert_eq!(at(&spread, -3.5, 10.5), [0, 0, 255, 255]);
        assert_eq!(
            spread.rect,
            Rect::from_xywh(-5.0, -5.0, 30.0, 30.0),
            "and no further"
        );

        let soft = draw(
            &[shadows(vec![layer(
                ShadowKind::Outset,
                0.0,
                10.0,
                0.0,
                BLUE,
            )])],
            1.0,
        );
        // Blur 10 is a deviation of 5: half strength at the edge, faint 3 deviations out.
        let edge = at(&soft, 20.5, 10.5)[3];
        assert!((100..=150).contains(&edge), "edge alpha {edge}");
        assert!(
            at(&soft, 34.5, 10.5)[3] < 8,
            "the tail is drawn to 1.5 blur radii"
        );
        assert_eq!(at(&soft, 10.5, 10.5)[3], 0);
    }

    #[test]
    fn an_inset_shadow_shows_only_inside_its_box() {
        let output = draw(
            &[shadows(vec![layer(ShadowKind::Inset, 5.0, 0.0, 0.0, BLUE)])],
            1.0,
        );
        assert_eq!(
            at(&output, 2.5, 10.5),
            [0, 0, 255, 255],
            "the strip the hole moved off"
        );
        assert_eq!(at(&output, 10.5, 10.5)[3], 0, "the hole");
    }

    #[test]
    fn the_first_listed_shadow_is_on_top() {
        let output = draw(
            &[shadows(vec![
                layer(ShadowKind::Outset, 5.0, 0.0, 0.0, RED),
                layer(ShadowKind::Outset, 10.0, 0.0, 0.0, BLUE),
            ])],
            1.0,
        );
        assert_eq!(at(&output, 22.5, 10.5), [255, 0, 0, 255]);
        assert_eq!(at(&output, 27.5, 10.5), [0, 0, 255, 255]);
    }

    #[test]
    fn a_rounded_box_casts_a_rounded_shadow() {
        let round = DisplayItem::BoxShadow(BoxShadowItem {
            node: NodeId(1),
            shape: RoundedRect::new(
                Rect::from_xywh(0.0, 0.0, 20.0, 20.0),
                CornerRadii::uniform(Radius::circular(Px(10.0))),
            ),
            layers: vec![layer(ShadowKind::Outset, 0.0, 0.0, 4.0, BLUE)],
        });
        let output = draw(&[round], 1.0);
        assert_eq!(at(&output, -3.5, 10.5), [0, 0, 255, 255], "the side");
        assert_eq!(at(&output, -3.5, -3.5)[3], 0, "the corner stays round");
    }
}

mod pictures {
    use super::{LIMIT, RasterOutput, at};
    use crate::domain::geometry::{CornerRadii, Px, Radius, Rect};
    use crate::domain::ids::{NodeId, ResourceId};
    use crate::domain::image::{ImageFit, ImageItem};
    use crate::domain::item::DisplayItem;
    use crate::domain::resources::{ImageData, Resource, ResourceTable};

    fn table(width: u32, height: u32, pixels: Vec<u8>) -> (ResourceTable, ResourceId) {
        let Ok(image) = ImageData::rgba8(width, height, pixels.into()) else {
            panic!("valid pixels");
        };
        let mut table = ResourceTable::new();
        let id = table.insert(Resource::Image(image));
        (table, id)
    }

    fn draw(
        table: &ResourceTable,
        resource: ResourceId,
        fit: ImageFit,
        radii: CornerRadii,
    ) -> RasterOutput {
        let items = [DisplayItem::Image(ImageItem {
            node: NodeId(1),
            resource,
            rect: Rect::from_xywh(0.0, 0.0, 20.0, 20.0),
            fit,
            radii,
        })];
        let Some(output) =
            crate::adapters::secondary::raster::draw::part(&items, table, 1.0, LIMIT)
        else {
            panic!("the image rasterises");
        };
        output
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    #[test]
    fn an_image_fills_its_box() {
        let (table, id) = table(2, 2, [RED, BLUE, BLUE, RED].concat());
        let output = draw(&table, id, ImageFit::Fill, CornerRadii::ZERO);
        assert_eq!(at(&output, 2.5, 2.5), RED);
        assert_eq!(at(&output, 17.5, 2.5), BLUE);
        assert_eq!(at(&output, 17.5, 17.5), RED);
    }

    #[test]
    fn contain_centres_the_image_and_leaves_the_rest_empty() {
        let (table, id) = table(2, 1, [RED, BLUE].concat());
        let output = draw(&table, id, ImageFit::Contain, CornerRadii::ZERO);
        // 2:1 into a square: 20 x 10, from y 5 to 15.
        assert_eq!(at(&output, 2.5, 2.5)[3], 0, "above the image");
        assert_eq!(at(&output, 2.5, 10.5), RED);
        assert_eq!(at(&output, 17.5, 10.5), BLUE);
        assert_eq!(
            at(&output, 2.5, 17.5)[3],
            0,
            "below it, not smeared edge pixels"
        );
    }

    #[test]
    fn corner_radii_round_the_image_and_a_missing_one_draws_nothing() {
        let (table, id) = table(1, 1, RED.to_vec());
        let round = CornerRadii::uniform(Radius::circular(Px(10.0)));
        let output = draw(&table, id, ImageFit::Fill, round);
        assert_eq!(at(&output, 0.5, 0.5)[3], 0);
        assert_eq!(at(&output, 10.5, 10.5), RED);

        let missing = draw(&table, ResourceId(42), ImageFit::Fill, CornerRadii::ZERO);
        assert_eq!(at(&missing, 10.5, 10.5)[3], 0);
    }
}

/// The T10 filter-region check: `filter: blur(8px)` on a 100x100 box rasterises at least
/// 148x148 CSS px and fades out before its edge, and a drop shadow offset 20px is not cut.
#[test]
fn a_blurred_box_and_an_offset_drop_shadow_are_not_cut_off() {
    let square = Rect::from_xywh(0.0, 0.0, 100.0, 100.0);
    let blurred = draw(&filtered(vec![Filter::Blur(Px(8.0))], square, RED), 1.0);
    assert_eq!(blurred.rect, Rect::from_xywh(-24.0, -24.0, 148.0, 148.0));
    let (width, height) = size(&blurred);
    for i in 0..width {
        for (x, y) in [(i, 0), (i, height - 1), (0, i), (width - 1, i)] {
            assert!(pixel(&blurred, x, y)[3] <= 1, "hard cut at ({x}, {y})");
        }
    }

    let shadow = Filter::DropShadow {
        offset_x: Px(20.0),
        offset_y: Px(0.0),
        blur: Px(4.0),
        color: BLUE,
    };
    let shadowed = draw(&filtered(vec![shadow], square, RED), 1.0);
    // The shadow's far edge sits at x 120 and fades out by 120 + 3 x 4.
    assert!(shadowed.rect.right().get() >= 132.0, "{:?}", shadowed.rect);
    // 2.9 deviations inside the shadow's blurred edge: solid.
    assert!(
        at(&shadowed, 108.5, 50.5)[3] > 250,
        "the shadow past the box"
    );
    assert!(
        at(&shadowed, 131.5, 50.5)[3] <= 1,
        "faded out before the raster's edge"
    );
}
