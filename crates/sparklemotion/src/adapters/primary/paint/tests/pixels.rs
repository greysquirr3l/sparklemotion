//! Pixel tests: each paints a small list through GPUI's real renderer and checks pixels.
//!
//! The page behind the element is white. Coordinates are CSS pixels; the harness reads the
//! device pixel under them, so the tests hold at any scale factor.

use std::cell::RefCell;
use std::rc::Rc;

use super::harness::{Scene, inked, near};
use crate::adapters::primary::paint::{
    Degraded, DegradedKind, Painter, RasterOutput, RasterPort, RasterRequest,
};
use crate::domain::border::{BorderItem, BorderSide, BorderStyle};
use crate::domain::classifier::RasterReason;
use crate::domain::clip::{ClipShape, PopClipItem, PushClipItem};
use crate::domain::color::{ColorSpace, Rgba};
use crate::domain::fill::{
    ColorStop, ColorStops, Fill, FillItem, LinearGradient, RadialGradient, Repeat,
};
use crate::domain::geometry::{CornerRadii, Point, Px, Radius, Rect, RoundedRect, Size};
use crate::domain::ids::{NodeId, ResourceId};
use crate::domain::image::{ImageFit, ImageItem};
use crate::domain::item::DisplayItem;
use crate::domain::resources::{ImageData, Resource, ResourceTable};
use crate::domain::shadow::{BoxShadowItem, ShadowKind, ShadowLayer};
use crate::domain::stacking::{
    Filter, Opacity, PopStackingContextItem, PushStackingContextItem, Transform,
};
use crate::domain::text::GlyphRunItem;
use crate::domain::transform::Affine2;

const RED: Rgba = Rgba::srgb(1.0, 0.0, 0.0, 1.0);
const GREEN: Rgba = Rgba::srgb(0.0, 1.0, 0.0, 1.0);
const BLUE: Rgba = Rgba::srgb(0.0, 0.0, 1.0, 1.0);
const N: NodeId = NodeId(7);

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_xywh(x, y, w, h)
}

fn fill(shape: RoundedRect, fill: Fill) -> DisplayItem {
    DisplayItem::Fill(FillItem {
        node: N,
        shape,
        fill,
    })
}

fn solid(r: Rect, color: Rgba) -> DisplayItem {
    fill(RoundedRect::square(r), Fill::Solid(color))
}

fn stops(colors: &[Rgba]) -> ColorStops {
    let steps = colors.len().saturating_sub(1).max(1);
    let list = colors
        .iter()
        .enumerate()
        .map(|(i, color)| ColorStop {
            offset: f32::from(u8::try_from(i).expect("few stops"))
                / f32::from(u8::try_from(steps).expect("few stops")),
            color: *color,
        })
        .collect();
    ColorStops::new(list).expect("ordered")
}

fn linear(angle: f32, colors: &[Rgba], space: ColorSpace) -> Fill {
    Fill::Linear(LinearGradient {
        angle_degrees: angle,
        stops: stops(colors),
        space,
        repeat: Repeat::Clamp,
    })
}

fn side(width: f32, color: Rgba, style: BorderStyle) -> BorderSide {
    BorderSide {
        width: Px(width),
        style,
        color,
    }
}

fn border(shape: RoundedRect, sides: [BorderSide; 4]) -> DisplayItem {
    let [top, right, bottom, left] = sides;
    DisplayItem::Border(BorderItem {
        node: N,
        shape,
        top,
        right,
        bottom,
        left,
    })
}

fn clip(shape: ClipShape) -> DisplayItem {
    DisplayItem::PushClip(PushClipItem { node: N, shape })
}

fn pop_clip() -> DisplayItem {
    DisplayItem::PopClip(PopClipItem { node: N })
}

fn context(edit: impl FnOnce(&mut PushStackingContextItem)) -> DisplayItem {
    let mut item = PushStackingContextItem::plain(N, rect(0.0, 0.0, 100.0, 100.0));
    edit(&mut item);
    DisplayItem::PushStackingContext(item)
}

fn pop_context() -> DisplayItem {
    DisplayItem::PopStackingContext(PopStackingContextItem { node: N })
}

fn kinds(report: &[Degraded]) -> Vec<DegradedKind> {
    report.iter().map(|d| d.kind).collect()
}

#[test]
fn paint_solid_fill_with_rounded_corners() {
    let shape = RoundedRect::new(
        rect(10.0, 10.0, 40.0, 40.0),
        CornerRadii::uniform(Radius::circular(Px(12.0))),
    );
    let shot = Scene::new(
        vec![fill(shape, Fill::Solid(RED))],
        ResourceTable::new(),
        64.0,
        64.0,
    )
    .shot();
    assert!(near(shot.at(30.0, 30.0), [255, 0, 0], 2), "centre is red");
    assert!(
        near(shot.at(10.5, 10.5), [255, 255, 255], 2),
        "the corner is cut off"
    );
    assert!(
        near(shot.at(30.0, 10.5), [255, 0, 0], 2),
        "the top edge between corners is red"
    );
    assert!(
        near(shot.at(55.0, 30.0), [255, 255, 255], 2),
        "outside is the page"
    );
    assert_eq!(shot.report, Vec::new());
}

/// A transform that only moves its subtree by whole pixels needs no raster layer: the items, and
/// the clips among them, are painted at the moved place, and moves add up.
#[test]
fn paint_a_move_by_whole_pixels_is_native() {
    let moved = |x, y| context(|c| c.transform = Transform::Affine(Affine2::translate(x, y)));
    let shot = Scene::new(
        vec![
            moved(20.0, 0.0),
            moved(0.0, 30.0),
            DisplayItem::PushClip(PushClipItem {
                node: N,
                shape: ClipShape::Rect(rect(0.0, 0.0, 10.0, 5.0)),
            }),
            solid(rect(0.0, 0.0, 10.0, 10.0), RED),
            DisplayItem::PopClip(PopClipItem { node: N }),
            pop_context(),
            solid(rect(0.0, 0.0, 10.0, 10.0), GREEN),
            pop_context(),
            solid(rect(0.0, 0.0, 10.0, 10.0), BLUE),
        ],
        ResourceTable::new(),
        64.0,
        64.0,
    )
    .shot();
    assert!(near(shot.at(25.0, 32.0), [255, 0, 0], 2), "both moves");
    assert!(
        near(shot.at(25.0, 38.0), [255, 255, 255], 2),
        "the clip moves with what it clips"
    );
    assert!(near(shot.at(25.0, 5.0), [0, 255, 0], 2), "the outer move");
    assert!(near(shot.at(5.0, 5.0), [0, 0, 255], 2), "no move is left");
    assert_eq!(shot.report, Vec::new(), "nothing is approximated");
}

#[test]
fn paint_document_origin_follows_the_element() {
    // The element fills the window, so the document origin is the window origin; a fill at
    // (0, 0) must touch the top-left corner and not be shifted.
    let shot = Scene::new(
        vec![solid(rect(0.0, 0.0, 4.0, 4.0), BLUE)],
        ResourceTable::new(),
        32.0,
        32.0,
    )
    .shot();
    assert!(near(shot.at(0.5, 0.5), [0, 0, 255], 2));
    assert!(near(shot.at(5.0, 5.0), [255, 255, 255], 2));
}

#[test]
fn paint_two_stop_gradient_uses_the_css_angle() {
    // 180deg is `to bottom`: red at the top, blue at the bottom.
    let item = fill(
        RoundedRect::square(rect(0.0, 0.0, 40.0, 40.0)),
        linear(180.0, &[RED, BLUE], ColorSpace::Srgb),
    );
    let shot = Scene::new(vec![item], ResourceTable::new(), 40.0, 40.0).shot();
    let top = shot.at(20.0, 1.0);
    let bottom = shot.at(20.0, 39.0);
    assert!(top[0] > 230 && top[2] < 25, "top is red: {top:?}");
    assert!(
        bottom[2] > 230 && bottom[0] < 25,
        "bottom is blue: {bottom:?}"
    );
    let left = shot.at(1.0, 20.0);
    let right = shot.at(39.0, 20.0);
    assert!(
        near(left, [right[0], right[1], right[2]], 3),
        "no horizontal change"
    );
}

#[test]
fn paint_oklab_gradient_differs_from_srgb_in_the_middle() {
    let box_at = |x: f32, space| {
        fill(
            RoundedRect::square(rect(x, 0.0, 20.0, 40.0)),
            linear(90.0, &[RED, BLUE], space),
        )
    };
    let shot = Scene::new(
        vec![
            box_at(0.0, ColorSpace::Srgb),
            box_at(30.0, ColorSpace::Oklab),
        ],
        ResourceTable::new(),
        60.0,
        40.0,
    )
    .shot();
    let srgb = shot.at(10.0, 20.0);
    let oklab = shot.at(40.0, 20.0);
    assert!(
        !near(srgb, [oklab[0], oklab[1], oklab[2]], 6),
        "{srgb:?} vs {oklab:?}"
    );
}

#[test]
fn paint_border_leaves_the_inside_transparent() {
    let sides = [side(3.0, GREEN, BorderStyle::Solid); 4];
    let shot = Scene::new(
        vec![
            solid(rect(0.0, 0.0, 64.0, 64.0), BLUE),
            border(RoundedRect::square(rect(10.0, 10.0, 40.0, 40.0)), sides),
        ],
        ResourceTable::new(),
        64.0,
        64.0,
    )
    .shot();
    assert!(near(shot.at(11.0, 30.0), [0, 255, 0], 2), "left border");
    assert!(
        near(shot.at(30.0, 30.0), [0, 0, 255], 2),
        "inside shows what is behind"
    );
    assert_eq!(shot.report, Vec::new());
}

#[test]
fn paint_dashed_border_with_round_corners_has_gaps_and_rounded_corners() {
    let shape = RoundedRect::new(
        rect(4.0, 4.0, 80.0, 40.0),
        CornerRadii::uniform(Radius::circular(Px(10.0))),
    );
    // 3px with circular radii: the raster draws it, for Chrome's dash pattern.
    let sides = [side(3.0, BLUE, BorderStyle::Dashed); 4];
    let shot = Scene::new(vec![border(shape, sides)], ResourceTable::new(), 88.0, 48.0).shot();
    let blue = |p: image::Rgba<u8>| p.0[2] > 150 && p.0[0] < 120;
    let painted = shot.count(16.0, 4.0, 56.0, 2.0, blue);
    let total = shot.count(16.0, 4.0, 56.0, 2.0, |_| true);
    assert!(
        painted > total / 4,
        "the top edge is drawn: {painted}/{total}"
    );
    assert!(painted < total * 9 / 10, "and has gaps: {painted}/{total}");
    assert!(
        near(shot.at(4.5, 4.5), [255, 255, 255], 30),
        "the corner is rounded"
    );
    assert_eq!(
        kinds(&shot.report),
        vec![DegradedKind::Approximated(
            RasterReason::UnsupportedBorderStyle
        )],
        "a dashed border over rounded corners is rasterised, for Chrome's dashes"
    );
}

#[test]
fn paint_per_side_colours_are_mitred_at_the_corners() {
    let sides = [
        side(4.0, RED, BorderStyle::Solid),
        side(4.0, GREEN, BorderStyle::Solid),
        side(4.0, BLUE, BorderStyle::Solid),
        side(4.0, GREEN, BorderStyle::Solid),
    ];
    let shot = Scene::new(
        vec![border(
            RoundedRect::square(rect(8.0, 8.0, 48.0, 48.0)),
            sides,
        )],
        ResourceTable::new(),
        64.0,
        64.0,
    )
    .shot();
    assert!(near(shot.at(32.0, 9.0), [255, 0, 0], 2), "top");
    assert!(near(shot.at(32.0, 54.0), [0, 0, 255], 2), "bottom");
    assert!(near(shot.at(9.0, 32.0), [0, 255, 0], 2), "left");
    // The corner is split along the mitre line from the outer corner to the inner one.
    assert!(
        near(shot.at(10.0, 9.0), [255, 0, 0], 2),
        "the top side owns the corner above the mitre"
    );
    assert!(
        near(shot.at(9.0, 10.0), [0, 255, 0], 2),
        "the left side owns the corner below the mitre"
    );
    assert_eq!(
        shot.report,
        Vec::new(),
        "a border with square corners is drawn natively"
    );
}

#[test]
fn paint_per_side_colours_over_rounded_corners_falls_back_and_reports_it() {
    let shape = RoundedRect::new(
        rect(8.0, 8.0, 48.0, 48.0),
        CornerRadii::uniform(Radius::circular(Px(6.0))),
    );
    let sides = [
        side(4.0, RED, BorderStyle::Solid),
        side(4.0, GREEN, BorderStyle::Solid),
        side(4.0, BLUE, BorderStyle::Solid),
        side(4.0, GREEN, BorderStyle::Solid),
    ];
    let shot = Scene::new(vec![border(shape, sides)], ResourceTable::new(), 64.0, 64.0).shot();
    assert!(near(shot.at(32.0, 9.0), [255, 0, 0], 2), "top");
    assert_eq!(
        kinds(&shot.report),
        vec![DegradedKind::Approximated(
            RasterReason::PerSideBorderColors
        )]
    );
}

#[test]
fn paint_a_multi_stop_gradient_runs_down_the_box() {
    let shape = RoundedRect::square(rect(10.0, 10.0, 40.0, 40.0));
    let shot = Scene::new(
        vec![fill(
            shape,
            linear(180.0, &[RED, GREEN, BLUE], ColorSpace::Srgb),
        )],
        ResourceTable::new(),
        64.0,
        64.0,
    )
    .shot();
    assert!(near(shot.at(30.0, 10.0), [255, 0, 0], 16), "the first stop");
    assert!(
        near(shot.at(30.0, 30.0), [0, 255, 0], 8),
        "the middle stop is in the middle"
    );
    assert!(
        near(shot.at(30.0, 49.0), [0, 0, 255], 24),
        "the last stop: {:?}",
        shot.at(30.0, 49.0)
    );
    // GPUI's wgpu shader interpolates sRGB gradients with a gamma curve (the red-to-green
    // midpoint reads about [52, 58, 1] on Linux), so the blends are checked where Metal draws them.
    if cfg!(target_os = "macos") {
        assert!(
            near(shot.at(30.0, 20.0), [128, 128, 0], 8),
            "the first span blends red into green: {:?}",
            shot.at(30.0, 20.0)
        );
        assert!(
            near(shot.at(30.0, 40.0), [0, 128, 128], 8),
            "the second span blends green into blue: {:?}",
            shot.at(30.0, 40.0)
        );
    }
    assert_eq!(shot.report, Vec::new(), "no rasteriser was needed");
}

#[test]
fn paint_box_shadow_darkens_outside_the_box() {
    let item = DisplayItem::BoxShadow(BoxShadowItem {
        node: N,
        shape: RoundedRect::square(rect(16.0, 16.0, 32.0, 32.0)),
        layers: vec![ShadowLayer {
            kind: ShadowKind::Outset,
            offset_x: Px(6.0),
            offset_y: Px(6.0),
            blur: Px(0.0),
            spread: Px(0.0),
            color: Rgba::BLACK,
        }],
    });
    let shot = Scene::new(vec![item], ResourceTable::new(), 64.0, 64.0).shot();
    assert!(
        near(shot.at(51.0, 51.0), [0, 0, 0], 10),
        "offset shadow below-right"
    );
    assert!(
        near(shot.at(10.0, 10.0), [255, 255, 255], 2),
        "nothing above-left"
    );
}

#[test]
fn paint_rect_clip_cuts_what_is_inside() {
    let items = vec![
        clip(ClipShape::Rect(rect(0.0, 0.0, 30.0, 64.0))),
        solid(rect(0.0, 0.0, 64.0, 64.0), RED),
        pop_clip(),
        solid(rect(40.0, 0.0, 10.0, 10.0), BLUE),
    ];
    let shot = Scene::new(items, ResourceTable::new(), 64.0, 64.0).shot();
    assert!(near(shot.at(20.0, 30.0), [255, 0, 0], 2));
    assert!(
        near(shot.at(35.0, 30.0), [255, 255, 255], 2),
        "clipped away"
    );
    assert!(
        near(shot.at(45.0, 5.0), [0, 0, 255], 2),
        "the clip ended at its pop"
    );
}

#[test]
fn paint_rounded_clip_without_a_rasteriser_falls_back_to_its_box() {
    let shape = RoundedRect::new(
        rect(0.0, 0.0, 30.0, 30.0),
        CornerRadii::uniform(Radius::circular(Px(10.0))),
    );
    let items = vec![
        clip(ClipShape::Rounded(shape)),
        solid(rect(0.0, 0.0, 64.0, 64.0), RED),
        pop_clip(),
    ];
    let shot = Scene::new(items, ResourceTable::new(), 64.0, 64.0).shot();
    assert!(
        near(shot.at(40.0, 40.0), [255, 255, 255], 2),
        "clipped to the box"
    );
    assert!(near(shot.at(15.0, 15.0), [255, 0, 0], 2));
    assert_eq!(
        kinds(&shot.report),
        vec![DegradedKind::Approximated(RasterReason::RoundedClip)]
    );
}

#[test]
fn paint_opacity_on_one_primitive_is_exact() {
    let items = vec![
        context(|c| c.opacity = Opacity::new(0.5)),
        solid(rect(0.0, 0.0, 32.0, 32.0), RED),
        pop_context(),
    ];
    let shot = Scene::new(items, ResourceTable::new(), 32.0, 32.0).shot();
    assert!(
        near(shot.at(16.0, 16.0), [255, 128, 128], 3),
        "{:?}",
        shot.at(16.0, 16.0)
    );
    assert_eq!(shot.report, Vec::new());
}

#[test]
fn paint_group_opacity_without_a_rasteriser_fades_each_primitive_and_reports_it() {
    let items = vec![
        context(|c| c.opacity = Opacity::new(0.5)),
        solid(rect(0.0, 0.0, 20.0, 32.0), RED),
        solid(rect(10.0, 0.0, 22.0, 32.0), RED),
        pop_context(),
    ];
    let shot = Scene::new(items, ResourceTable::new(), 32.0, 32.0).shot();
    assert!(near(shot.at(5.0, 16.0), [255, 128, 128], 3));
    // The overlap shows: per-primitive fading stacks where a group would not.
    assert!(
        near(shot.at(15.0, 16.0), [255, 64, 64], 4),
        "{:?}",
        shot.at(15.0, 16.0)
    );
    assert_eq!(
        kinds(&shot.report),
        vec![DegradedKind::Approximated(RasterReason::GroupOpacity)]
    );
}

#[test]
fn paint_wide_gamut_colour_is_gamut_mapped() {
    let p3 = Rgba::display_p3(0.0, 1.0, 0.0, 1.0);
    let shot = Scene::new(
        vec![solid(rect(0.0, 0.0, 16.0, 16.0), p3)],
        ResourceTable::new(),
        16.0,
        16.0,
    )
    .shot();
    let expected = p3.gamut_mapped_srgb().to_srgb8();
    let got = shot.at(8.0, 8.0);
    assert!(
        near(got, [expected[0], expected[1], expected[2]], 3),
        "{got:?} vs {expected:?}"
    );
}

/// A rasteriser that paints every request green and remembers what it was asked.
#[derive(Default)]
struct Green {
    requests: Rc<RefCell<Vec<(RasterReason, usize)>>>,
    refuse: bool,
}

impl RasterPort for Green {
    fn rasterize(&mut self, request: &RasterRequest<'_>) -> Option<RasterOutput> {
        self.requests
            .borrow_mut()
            .push((request.reason, request.items.items().len()));
        if self.refuse {
            return None;
        }
        let image = ImageData::rgba8(1, 1, vec![0, 255, 0, 255].into()).ok()?;
        Some(RasterOutput {
            image,
            rect: request.bounds,
        })
    }
}

fn radial() -> Fill {
    Fill::Radial(RadialGradient {
        center: Point::new(Px(16.0), Px(16.0)),
        radii: Size::new(Px(16.0), Px(16.0)),
        stops: stops(&[RED, BLUE]),
        space: ColorSpace::Srgb,
        repeat: Repeat::Clamp,
    })
}

#[test]
fn paint_raster_port_paints_what_gpui_cannot() {
    let requests = Rc::new(RefCell::new(Vec::new()));
    let port = Green {
        requests: Rc::clone(&requests),
        refuse: false,
    };
    let items = vec![
        fill(RoundedRect::square(rect(0.0, 0.0, 32.0, 32.0)), radial()),
        context(|c| c.filters = vec![Filter::Grayscale(1.0)]),
        solid(rect(40.0, 0.0, 20.0, 20.0), RED),
        pop_context(),
    ];
    let mut scene = Scene::with_painter(
        items,
        ResourceTable::new(),
        Painter::with_raster(Box::new(port)),
        64.0,
        32.0,
    );
    let shot = scene.shot();
    // A one-pixel raster stretched over its box picks up a little filtering at the edges.
    assert!(
        near(shot.at(16.0, 16.0), [0, 255, 0], 6),
        "the radial gradient came from the port"
    );
    assert!(
        near(shot.at(50.0, 10.0), [0, 255, 0], 6),
        "the filtered group did too"
    );
    let asked = requests.borrow();
    assert_eq!(
        *asked,
        [(RasterReason::RadialGradient, 1), (RasterReason::Filter, 3)],
        "the group went whole, push to pop, and each part was rasterised once"
    );
    assert_eq!(shot.report, Vec::new());
    assert_eq!(shot.stats.raster_images, 2);
    assert_eq!(
        shot.stats.raster_hits,
        2 * shot.stats.frames.saturating_sub(1),
        "later frames reuse the rasters"
    );
}

#[test]
fn paint_a_refusing_rasteriser_falls_back_to_the_approximation() {
    let port = Green {
        requests: Rc::default(),
        refuse: true,
    };
    let items = vec![fill(
        RoundedRect::square(rect(0.0, 0.0, 32.0, 32.0)),
        radial(),
    )];
    let shot = Scene::with_painter(
        items,
        ResourceTable::new(),
        Painter::with_raster(Box::new(port)),
        32.0,
        32.0,
    )
    .shot();
    assert!(
        near(shot.at(16.0, 16.0), [128, 0, 128], 3),
        "average of the stops"
    );
    assert_eq!(
        kinds(&shot.report),
        vec![DegradedKind::RasterFailed(RasterReason::RadialGradient)]
    );
}

fn checker() -> ResourceTable {
    // 8 x 8 in four solid 4 x 4 quadrants: red, green / blue, white. Solid quadrants keep the
    // sampled colour exact away from the seams when the image is scaled.
    let quadrant = |x: u32, y: u32| match (x < 4, y < 4) {
        (true, true) => [255, 0, 0, 255],
        (false, true) => [0, 255, 0, 255],
        (true, false) => [0, 0, 255, 255],
        (false, false) => [255, 255, 255, 255],
    };
    let pixels: Vec<u8> = (0..8)
        .flat_map(|y| (0..8).flat_map(move |x| quadrant(x, y)))
        .collect();
    let mut table = ResourceTable::new();
    let data = ImageData::rgba8(8, 8, pixels.into()).expect("8 x 8");
    table.insert(Resource::Image(data));
    table
}

fn picture(r: Rect, fit: ImageFit) -> DisplayItem {
    DisplayItem::Image(ImageItem {
        node: N,
        resource: ResourceId(0),
        rect: r,
        fit,
        radii: CornerRadii::ZERO,
    })
}

#[test]
fn paint_image_fill_stretches_to_the_box() {
    let shot = Scene::new(
        vec![picture(rect(0.0, 0.0, 40.0, 40.0), ImageFit::Fill)],
        checker(),
        40.0,
        40.0,
    )
    .shot();
    assert!(
        near(shot.at(5.0, 5.0), [255, 0, 0], 3),
        "{:?}",
        shot.at(5.0, 5.0)
    );
    assert!(near(shot.at(35.0, 5.0), [0, 255, 0], 3));
    assert!(near(shot.at(5.0, 35.0), [0, 0, 255], 3));
}

#[test]
fn paint_image_contain_is_centred_in_its_box() {
    let shot = Scene::new(
        vec![picture(rect(0.0, 0.0, 80.0, 40.0), ImageFit::Contain)],
        checker(),
        80.0,
        40.0,
    )
    .shot();
    assert!(
        near(shot.at(10.0, 20.0), [255, 255, 255], 2),
        "empty band on the left"
    );
    assert!(
        near(shot.at(25.0, 5.0), [255, 0, 0], 3),
        "image starts at x = 20"
    );
    assert!(
        near(shot.at(70.0, 20.0), [255, 255, 255], 2),
        "empty band on the right"
    );
}

#[test]
fn paint_missing_resources_draw_nothing_and_report_once() {
    let run = DisplayItem::GlyphRun(GlyphRunItem {
        node: N,
        font: ResourceId(9),
        synthesis: crate::domain::font::FontSynthesis::NONE,
        variations: std::sync::Arc::from([]),
        size: Px(12.0),
        origin: Point::new(Px(2.0), Px(12.0)),
        glyphs: vec![crate::domain::text::PositionedGlyph {
            id: crate::domain::ids::GlyphId(3),
            x: Px(0.0),
            y: Px(0.0),
        }],
        color: Rgba::BLACK,
        decorations: Vec::new(),
        shadows: std::sync::Arc::from([]),
    });
    let mut missing_image = picture(rect(0.0, 0.0, 10.0, 10.0), ImageFit::Fill);
    if let DisplayItem::Image(image) = &mut missing_image {
        image.resource = ResourceId(4);
    }
    let shot = Scene::new(vec![run, missing_image], ResourceTable::new(), 32.0, 32.0).shot();
    assert_eq!(shot.count(0.0, 0.0, 32.0, 32.0, inked), 0);
    assert_eq!(kinds(&shot.report), vec![DegradedKind::MissingResource]);
}

#[test]
fn paint_an_unchanged_list_creates_no_resources_on_the_next_frame() {
    let items = vec![
        picture(rect(0.0, 0.0, 20.0, 20.0), ImageFit::Fill),
        fill(RoundedRect::square(rect(20.0, 0.0, 20.0, 20.0)), radial()),
    ];
    let mut scene = Scene::new(items, checker(), 40.0, 20.0);
    let first = scene.shot();
    let second = scene.shot();
    assert!(
        second.stats.frames > first.stats.frames,
        "a second frame was painted"
    );
    assert_eq!(first.stats.image_decodes, 1);
    assert_eq!(
        second.stats.image_decodes, first.stats.image_decodes,
        "no new decode"
    );
    assert_eq!(
        second.stats.font_registrations,
        first.stats.font_registrations
    );
    assert_eq!(second.stats.cached_images, 1, "the image stays cached");
    assert_eq!(second.stats.release_failures, 0);
    assert!(
        second.report.is_empty(),
        "the approximation was reported on the first frame only"
    );
    assert_eq!(first.image, second.image, "and the frames are identical");
}

#[test]
fn paint_holds_at_scale_one_and_two() {
    let items = vec![solid(rect(8.0, 8.0, 8.0, 8.0), RED)];
    let mut scene = Scene::new(items, ResourceTable::new(), 32.0, 32.0);
    scene.set_scale(1.0);
    let one = scene.shot();
    scene.set_scale(2.0);
    let two = scene.shot();
    assert_eq!(one.image.width(), 32);
    assert_eq!(two.image.width(), 64);
    for shot in [&one, &two] {
        assert!(near(shot.at(12.0, 12.0), [255, 0, 0], 2));
        assert!(near(shot.at(7.0, 12.0), [255, 255, 255], 2));
        assert!(near(shot.at(17.0, 12.0), [255, 255, 255], 2));
    }
}

/// Hoefler Text Ornaments declares the typographic family "Hoefler Text", but GPUI's Hoefler
/// Text is the text face, with other glyph ids. The engine's font selection has been seen to
/// pick the ornaments face for `font-family: Hoefler Text`; drawing its glyph ids in GPUI's face
/// would draw the wrong glyphs, so the run is drawn from the ornaments face's own outlines and
/// the fallback is reported.
#[test]
#[cfg(target_os = "macos")]
fn paint_a_face_gpui_cannot_match_is_drawn_from_its_outlines() {
    let path = "/System/Library/Fonts/Supplemental/Hoefler Text Ornaments.ttf";
    let bytes = std::fs::read(path).expect("a macOS system font");
    // What the engine reads from this file: typographic family, regular, upright.
    let metadata = crate::domain::font::FontMetadata {
        family_name: Some("Hoefler Text".to_owned()),
        ..crate::domain::font::FontMetadata::default()
    };
    let face = crate::domain::resources::FontData::with_metadata(bytes.into(), 0, metadata)
        .expect("non-empty");
    let mut table = ResourceTable::new();
    let font = table.insert(Resource::Font(face));
    let glyph = |id: u32, x: f32| crate::domain::text::PositionedGlyph {
        id: crate::domain::ids::GlyphId(id),
        x: Px(x),
        y: Px(0.0),
    };
    let run = DisplayItem::GlyphRun(GlyphRunItem {
        node: N,
        font,
        synthesis: crate::domain::font::FontSynthesis::NONE,
        variations: std::sync::Arc::from([]),
        size: Px(24.0),
        origin: Point::new(Px(4.0), Px(28.0)),
        glyphs: vec![glyph(48, 0.0), glyph(39, 20.0), glyph(42, 40.0)],
        color: Rgba::BLACK,
        decorations: Vec::new(),
        shadows: std::sync::Arc::from([]),
    });
    let shot = Scene::new(vec![run], table, 80.0, 40.0).shot();
    assert_eq!(kinds(&shot.report), vec![DegradedKind::FontDrawnAsOutlines]);
    assert!(
        shot.count(0.0, 0.0, 80.0, 40.0, inked) > 0,
        "the ornaments are drawn"
    );
}

/// A face GPUI has no font for (its metadata names a family the registered bytes do not carry)
/// is drawn from its outlines, at the engine's glyph ids and positions.
#[test]
fn paint_a_face_gpui_cannot_load_is_drawn_from_its_outlines() {
    use read_fonts::{FontRef, TableProvider as _};
    let bytes = crate::adapters::secondary::test_font::ttf_boxes("Sparklemotion Outline Box");
    let glyph_of = |c: char| {
        let font = FontRef::from_index(&bytes, 0).expect("parses");
        font.cmap()
            .expect("cmap")
            .map_codepoint(c)
            .expect("mapped")
            .to_u32()
    };
    let (h, i) = (glyph_of('H'), glyph_of('i'));
    let metadata = crate::domain::font::FontMetadata {
        family_name: Some("A Family GPUI Never Heard Of".to_owned()),
        ..crate::domain::font::FontMetadata::default()
    };
    let face = crate::domain::resources::FontData::with_metadata(bytes.into(), 0, metadata)
        .expect("non-empty");
    let mut table = ResourceTable::new();
    let font = table.insert(Resource::Font(face));
    let glyph = |id: u32, x: f32| crate::domain::text::PositionedGlyph {
        id: crate::domain::ids::GlyphId(id),
        x: Px(x),
        y: Px(0.0),
    };
    let run = DisplayItem::GlyphRun(GlyphRunItem {
        node: N,
        font,
        synthesis: crate::domain::font::FontSynthesis::NONE,
        variations: std::sync::Arc::from([]),
        size: Px(24.0),
        origin: Point::new(Px(4.0), Px(28.0)),
        glyphs: vec![glyph(h, 0.0), glyph(i, 20.0)],
        color: Rgba::BLACK,
        decorations: Vec::new(),
        shadows: std::sync::Arc::from([]),
    });
    let shot = Scene::new(vec![run], table, 80.0, 40.0).shot();
    assert_eq!(kinds(&shot.report), vec![DegradedKind::FontDrawnAsOutlines]);
    assert!(
        shot.count(0.0, 0.0, 80.0, 40.0, inked) > 0,
        "the outlines are drawn"
    );
    // Nothing is drawn left of the origin or below the baseline by more than the box outline.
    assert_eq!(shot.count(0.0, 0.0, 3.0, 40.0, inked), 0, "left of the run");
    assert_eq!(shot.count(0.0, 36.0, 80.0, 4.0, inked), 0, "below the run");
}
