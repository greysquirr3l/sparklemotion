//! One row per line of the T04 spike's feature table. Each row builds a tiny display list and
//! names the verdict the table gives.

use super::*;
use crate::domain::border::{BorderItem, BorderSide};
use crate::domain::clip::{PopClipItem, PushClipItem};
use crate::domain::color::Rgba;
use crate::domain::fill::{ColorStop, ColorStops, ConicGradient, FillItem, RadialGradient};
use crate::domain::geometry::{Affine2, Matrix3d, Point, Px, Radius, Rect, RoundedRect, Size};
use crate::domain::ids::{GlyphId, NodeId, ResourceId};
use crate::domain::image::ImageFit;
use crate::domain::path::{FillRule, LineCap, LineJoin, Path, PathCommand, PathItem, Stroke};
use crate::domain::shadow::{ShadowKind, ShadowLayer, TextShadow};
use crate::domain::stacking::{
    Filter, Isolation, Mask, MaskMode, MaskSource, Opacity, PopStackingContextItem, Transform,
};
use crate::domain::text::PositionedGlyph;

const N: NodeId = NodeId(1);

struct Row {
    feature: &'static str,
    items: Vec<DisplayItem>,
    /// Index of the item whose decision the row checks.
    index: usize,
    expect: Decision,
}

fn rect() -> Rect {
    Rect::from_xywh(0.0, 0.0, 100.0, 50.0)
}

fn square() -> RoundedRect {
    RoundedRect::square(rect())
}

fn elliptical() -> RoundedRect {
    let mut radii = CornerRadii::ZERO;
    radii.top_left = Radius {
        x: Px(8.0),
        y: Px(4.0),
    };
    RoundedRect::new(rect(), radii)
}

fn per_corner_circular() -> RoundedRect {
    let mut radii = CornerRadii::ZERO;
    radii.top_left = Radius::circular(Px(2.0));
    radii.bottom_right = Radius::circular(Px(12.0));
    RoundedRect::new(rect(), radii)
}

fn stops(n: usize) -> ColorStops {
    let step = 1.0 / f32::from(u8::try_from(n.saturating_sub(1).max(1)).unwrap_or(1));
    let list = (0..n)
        .map(|i| ColorStop {
            offset: step * f32::from(u8::try_from(i).unwrap_or(0)),
            color: Rgba::BLACK,
        })
        .collect();
    ColorStops::new(list).expect("valid stops")
}

fn linear(n: usize, space: ColorSpace, repeat: Repeat) -> Fill {
    Fill::Linear(LinearGradient {
        angle_degrees: 180.0,
        stops: stops(n),
        space,
        repeat,
    })
}

fn linear_at(angle_degrees: f32, n: usize, space: ColorSpace, repeat: Repeat) -> Fill {
    Fill::Linear(LinearGradient {
        angle_degrees,
        stops: stops(n),
        space,
        repeat,
    })
}

fn radial(repeat: Repeat) -> Fill {
    Fill::Radial(RadialGradient {
        center: Point::default(),
        radii: Size::new(Px(10.0), Px(10.0)),
        stops: stops(2),
        space: ColorSpace::Srgb,
        repeat,
    })
}

fn conic(repeat: Repeat) -> Fill {
    Fill::Conic(ConicGradient {
        center: Point::default(),
        from_degrees: 0.0,
        stops: stops(2),
        space: ColorSpace::Srgb,
        repeat,
    })
}

fn fill_item(shape: RoundedRect, fill: Fill) -> DisplayItem {
    DisplayItem::Fill(FillItem {
        node: N,
        shape,
        fill,
    })
}

fn side(style: BorderStyle, color: Rgba) -> BorderSide {
    BorderSide {
        width: Px(2.0),
        style,
        color,
    }
}

/// A box whose 3px dashed sides get as many dashes from GPUI as from Chrome: 13 across, 9 down.
fn chrome_dash_square() -> RoundedRect {
    RoundedRect::square(Rect::from_xywh(0.0, 0.0, 116.0, 80.0))
}

/// A box with 12px corners around which a 3px dashed border gets as many dashes from GPUI as
/// from Chrome.
fn chrome_dash_rounded() -> RoundedRect {
    RoundedRect::new(
        Rect::from_xywh(0.0, 0.0, 100.0, 53.0),
        CornerRadii::uniform(Radius::circular(Px(12.0))),
    )
}

/// A dashed side wide enough for GPUI's dash pattern to be Chrome's.
fn dashed(color: Rgba) -> BorderSide {
    BorderSide {
        width: Px(NATIVE_DASH_MIN_WIDTH),
        style: BorderStyle::Dashed,
        color,
    }
}

fn border(shape: RoundedRect, top: BorderSide, right: BorderSide) -> DisplayItem {
    DisplayItem::Border(BorderItem {
        node: N,
        shape,
        top,
        right,
        bottom: top,
        left: right,
    })
}

fn red() -> Rgba {
    Rgba::srgb(1.0, 0.0, 0.0, 1.0)
}

fn shadow_item(shape: RoundedRect, layers: Vec<ShadowLayer>) -> DisplayItem {
    DisplayItem::BoxShadow(BoxShadowItem {
        node: N,
        shape,
        layers,
    })
}

fn layer(kind: ShadowKind) -> ShadowLayer {
    ShadowLayer {
        kind,
        offset_x: Px(1.0),
        offset_y: Px(2.0),
        blur: Px(8.0),
        spread: Px(1.0),
        color: Rgba::BLACK,
    }
}

fn glyphs(shadows: Vec<TextShadow>) -> DisplayItem {
    let shadows: std::sync::Arc<[TextShadow]> = shadows.into();
    DisplayItem::GlyphRun(GlyphRunItem {
        node: N,
        font: ResourceId(0),
        synthesis: crate::domain::font::FontSynthesis::NONE,
        variations: std::sync::Arc::from([]),
        size: Px(16.0),
        origin: Point::default(),
        glyphs: vec![PositionedGlyph {
            id: GlyphId(5),
            x: Px(0.0),
            y: Px(0.0),
        }],
        color: Rgba::BLACK,
        decorations: Vec::new(),
        shadows,
    })
}

fn image(radii: CornerRadii) -> DisplayItem {
    DisplayItem::Image(ImageItem {
        node: N,
        resource: ResourceId(1),
        rect: rect(),
        fit: ImageFit::Cover,
        radii,
    })
}

fn triangle() -> Path {
    Path {
        commands: vec![
            PathCommand::MoveTo(Point::default()),
            PathCommand::LineTo(Point::new(Px(10.0), Px(0.0))),
            PathCommand::LineTo(Point::new(Px(0.0), Px(10.0))),
            PathCommand::Close,
        ],
    }
}

fn path_fill(fill: Fill) -> DisplayItem {
    DisplayItem::Path(PathItem {
        node: N,
        path: triangle(),
        paint: PathPaint::Fill {
            fill,
            rule: FillRule::NonZero,
        },
    })
}

fn path_stroke(fill: Fill) -> DisplayItem {
    DisplayItem::Path(PathItem {
        node: N,
        path: triangle(),
        paint: PathPaint::Stroke(Stroke {
            width: Px(2.0),
            fill,
            dashes: vec![Px(4.0), Px(2.0)],
            cap: LineCap::Round,
            join: LineJoin::Miter,
        }),
    })
}

fn clip(shape: ClipShape) -> Vec<DisplayItem> {
    vec![
        DisplayItem::PushClip(PushClipItem { node: N, shape }),
        DisplayItem::PopClip(PopClipItem { node: N }),
    ]
}

/// A stacking context tweaked by `set`, holding `children`; the push is item 0.
fn context(
    set: impl FnOnce(&mut PushStackingContextItem),
    children: Vec<DisplayItem>,
) -> Vec<DisplayItem> {
    let mut push = PushStackingContextItem::plain(N, rect());
    set(&mut push);
    let mut items = vec![DisplayItem::PushStackingContext(push)];
    items.extend(children);
    items.push(DisplayItem::PopStackingContext(PopStackingContextItem {
        node: N,
    }));
    items
}

fn two_boxes() -> Vec<DisplayItem> {
    vec![
        fill_item(square(), Fill::Solid(red())),
        fill_item(square(), Fill::Solid(Rgba::BLACK)),
    ]
}

fn one(item: DisplayItem) -> Vec<DisplayItem> {
    vec![item]
}

const NATIVE: Decision = Decision::Native;

const fn r(reason: RasterReason) -> Decision {
    Decision::Raster(reason)
}

fn row(feature: &'static str, items: Vec<DisplayItem>, expect: Decision) -> Row {
    Row {
        feature,
        items,
        index: 0,
        expect,
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one data row per feature in the spike table"
)]
fn rows() -> Vec<Row> {
    use ColorSpace::{LinearSrgb, Oklab, Srgb};
    use Repeat::{Clamp, Repeating};
    vec![
        // background colour, border, border-radius
        row(
            "solid background, square",
            one(fill_item(square(), Fill::Solid(red()))),
            NATIVE,
        ),
        row(
            "solid background, per-corner circular radii",
            one(fill_item(per_corner_circular(), Fill::Solid(red()))),
            NATIVE,
        ),
        row(
            "background, elliptical radii",
            one(fill_item(elliptical(), Fill::Solid(red()))),
            r(RasterReason::EllipticalRadii),
        ),
        row(
            "border, one solid colour",
            one(border(
                square(),
                side(BorderStyle::Solid, red()),
                side(BorderStyle::Solid, red()),
            )),
            NATIVE,
        ),
        row(
            "border, dashed, as many dashes as Chrome on every side",
            one(border(chrome_dash_square(), dashed(red()), dashed(red()))),
            NATIVE,
        ),
        row(
            "border, dashed, fewer dashes than Chrome on a side",
            one(border(square(), dashed(red()), dashed(red()))),
            raster(RasterReason::UnsupportedBorderStyle),
        ),
        row(
            "border, dashed under 3px",
            one(border(
                square(),
                side(BorderStyle::Dashed, red()),
                side(BorderStyle::Dashed, red()),
            )),
            raster(RasterReason::UnsupportedBorderStyle),
        ),
        row(
            "border, per-side widths with one colour",
            one(border(
                per_corner_circular(),
                BorderSide {
                    width: Px(4.0),
                    ..side(BorderStyle::Solid, red())
                },
                BorderSide {
                    width: Px(1.0),
                    ..side(BorderStyle::Solid, red())
                },
            )),
            NATIVE,
        ),
        row(
            "border, per-side colours",
            one(border(
                square(),
                side(BorderStyle::Solid, red()),
                side(BorderStyle::Solid, Rgba::BLACK),
            )),
            NATIVE,
        ),
        row(
            "border, per-side colours over rounded corners",
            one(border(
                per_corner_circular(),
                side(BorderStyle::Solid, red()),
                side(BorderStyle::Solid, Rgba::BLACK),
            )),
            r(RasterReason::PerSideBorderColors),
        ),
        row(
            "border, mixed solid and dashed sides",
            one(border(
                square(),
                side(BorderStyle::Solid, red()),
                dashed(red()),
            )),
            r(RasterReason::MixedBorderStyles),
        ),
        row(
            "border, dotted",
            one(border(
                square(),
                side(BorderStyle::Dotted, red()),
                side(BorderStyle::Dotted, red()),
            )),
            r(RasterReason::UnsupportedBorderStyle),
        ),
        row(
            "border, double",
            one(border(
                square(),
                side(BorderStyle::Double, red()),
                side(BorderStyle::Double, red()),
            )),
            r(RasterReason::UnsupportedBorderStyle),
        ),
        row(
            "border, groove",
            one(border(
                square(),
                side(BorderStyle::Groove, red()),
                side(BorderStyle::Groove, red()),
            )),
            r(RasterReason::UnsupportedBorderStyle),
        ),
        row(
            "border, elliptical radii",
            one(border(
                elliptical(),
                side(BorderStyle::Solid, red()),
                side(BorderStyle::Solid, red()),
            )),
            r(RasterReason::EllipticalRadii),
        ),
        // box-shadow
        row(
            "box-shadow, three outset layers and one inset",
            one(shadow_item(
                per_corner_circular(),
                vec![
                    layer(ShadowKind::Outset),
                    layer(ShadowKind::Outset),
                    layer(ShadowKind::Outset),
                    layer(ShadowKind::Inset),
                ],
            )),
            NATIVE,
        ),
        row(
            "text-shadow",
            one(glyphs(vec![TextShadow {
                offset_x: Px(1.0),
                offset_y: Px(1.0),
                blur: Px(2.0),
                color: Rgba::BLACK,
            }])),
            r(RasterReason::TextShadow),
        ),
        row(
            "text-shadow without blur",
            one(glyphs(vec![TextShadow {
                offset_x: Px(1.0),
                offset_y: Px(1.0),
                blur: Px(0.0),
                color: Rgba::BLACK,
            }])),
            NATIVE,
        ),
        row(
            "drop-shadow() filter",
            context(
                |c| {
                    c.filters = vec![Filter::DropShadow {
                        offset_x: Px(2.0),
                        offset_y: Px(2.0),
                        blur: Px(4.0),
                        color: Rgba::BLACK,
                    }];
                },
                one(fill_item(square(), Fill::Solid(red()))),
            ),
            r(RasterReason::Filter),
        ),
        // gradients
        row(
            "linear-gradient, two stops, sRGB",
            one(fill_item(square(), linear(2, Srgb, Clamp))),
            NATIVE,
        ),
        row(
            "linear-gradient, two stops, Oklab",
            one(fill_item(square(), linear(2, Oklab, Clamp))),
            NATIVE,
        ),
        row(
            "linear-gradient, two stops, linear-light interpolation",
            one(fill_item(square(), linear(2, LinearSrgb, Clamp))),
            r(RasterReason::GradientInterpolationSpace),
        ),
        row(
            "linear-gradient, three stops",
            one(fill_item(square(), linear(3, Srgb, Clamp))),
            NATIVE,
        ),
        row(
            "linear-gradient, five stops in Oklab",
            one(fill_item(square(), linear(5, Oklab, Clamp))),
            NATIVE,
        ),
        row(
            "linear-gradient, three stops across the box",
            one(fill_item(square(), linear_at(45.0, 3, Srgb, Clamp))),
            r(RasterReason::MultiStopGradient),
        ),
        row(
            "repeating-linear-gradient",
            one(fill_item(square(), linear(2, Srgb, Repeating))),
            r(RasterReason::RepeatingGradient),
        ),
        row(
            "radial-gradient",
            one(fill_item(square(), radial(Clamp))),
            r(RasterReason::RadialGradient),
        ),
        row(
            "repeating-radial-gradient",
            one(fill_item(square(), radial(Repeating))),
            r(RasterReason::RepeatingGradient),
        ),
        row(
            "conic-gradient",
            one(fill_item(square(), conic(Clamp))),
            r(RasterReason::ConicGradient),
        ),
        row(
            "repeating-conic-gradient",
            one(fill_item(square(), conic(Repeating))),
            r(RasterReason::RepeatingGradient),
        ),
        // clips
        row(
            "overflow: hidden, rectangle",
            clip(ClipShape::Rect(rect())),
            NATIVE,
        ),
        row(
            "overflow: hidden, square-cornered rounded rect",
            clip(ClipShape::Rounded(square())),
            NATIVE,
        ),
        row(
            "overflow: hidden with border-radius",
            clip(ClipShape::Rounded(per_corner_circular())),
            r(RasterReason::RoundedClip),
        ),
        row(
            "clip-path",
            clip(ClipShape::Path(triangle())),
            r(RasterReason::PathClip),
        ),
        // opacity
        row(
            "opacity on a single element",
            context(
                |c| c.opacity = Opacity::new(0.5),
                one(fill_item(square(), Fill::Solid(red()))),
            ),
            NATIVE,
        ),
        row(
            "opacity on a single image",
            context(
                |c| c.opacity = Opacity::new(0.5),
                one(image(CornerRadii::ZERO)),
            ),
            r(RasterReason::ImageOpacity),
        ),
        row(
            "opacity on an empty context",
            context(|c| c.opacity = Opacity::new(0.5), Vec::new()),
            NATIVE,
        ),
        row(
            "opacity on a group with overlaps",
            context(|c| c.opacity = Opacity::new(0.5), two_boxes()),
            r(RasterReason::GroupOpacity),
        ),
        row(
            "opacity on a group holding a nested context",
            context(
                |c| c.opacity = Opacity::new(0.5),
                context(|_| {}, one(fill_item(square(), Fill::Solid(red())))),
            ),
            r(RasterReason::GroupOpacity),
        ),
        row(
            "opaque context with many children",
            context(|_| {}, two_boxes()),
            NATIVE,
        ),
        // filters and friends
        row(
            "filter: blur",
            context(
                |c| c.filters = vec![Filter::Blur(Px(4.0))],
                one(fill_item(square(), Fill::Solid(red()))),
            ),
            r(RasterReason::Filter),
        ),
        row(
            "backdrop-filter",
            context(
                |c| c.backdrop_filters = vec![Filter::Blur(Px(10.0))],
                Vec::new(),
            ),
            r(RasterReason::BackdropFilter),
        ),
        row(
            "mix-blend-mode",
            context(
                |c| c.blend_mode = BlendMode::Multiply,
                one(fill_item(square(), Fill::Solid(red()))),
            ),
            r(RasterReason::BlendMode),
        ),
        row(
            "mask-image",
            context(
                |c| {
                    c.mask = Some(Mask {
                        source: MaskSource::Gradient(linear(2, Srgb, Clamp)),
                        rect: rect(),
                        mode: MaskMode::Alpha,
                    });
                },
                one(fill_item(square(), Fill::Solid(red()))),
            ),
            r(RasterReason::Mask),
        ),
        row(
            "transform, 2D",
            context(
                |c| c.transform = Transform::Affine(Affine2::rotate_degrees(10.0)),
                one(fill_item(square(), Fill::Solid(red()))),
            ),
            r(RasterReason::Transform),
        ),
        row(
            "transform, a move by whole pixels",
            context(
                |c| c.transform = Transform::Affine(Affine2::translate(3.0, -10.0)),
                one(fill_item(square(), Fill::Solid(red()))),
            ),
            NATIVE,
        ),
        row(
            "transform, a move by whole pixels written as a matrix",
            context(
                |c| {
                    let moved = Affine2::translate(3.0, -10.0);
                    c.transform = Transform::Matrix(Matrix3d::from_affine(moved));
                },
                one(fill_item(square(), Fill::Solid(red()))),
            ),
            NATIVE,
        ),
        row(
            "transform, a move by part of a pixel",
            context(
                |c| c.transform = Transform::Affine(Affine2::translate(0.0, -9.5)),
                one(fill_item(square(), Fill::Solid(red()))),
            ),
            r(RasterReason::Transform),
        ),
        row(
            "transform, a move with a scale",
            context(
                |c| c.transform = Transform::Affine(Affine2::scale(2.0, 1.0)),
                one(fill_item(square(), Fill::Solid(red()))),
            ),
            r(RasterReason::Transform),
        ),
        row(
            "transform, 3D",
            context(
                |c| {
                    let mut m = Matrix3d::IDENTITY;
                    m.columns[2][3] = -0.002;
                    c.transform = Transform::Matrix(m);
                },
                one(fill_item(square(), Fill::Solid(red()))),
            ),
            r(RasterReason::Transform),
        ),
        row(
            "transform, identity matrix",
            context(
                |c| c.transform = Transform::Affine(Affine2::IDENTITY),
                one(fill_item(square(), Fill::Solid(red()))),
            ),
            NATIVE,
        ),
        row(
            "isolation: isolate alone",
            context(
                |c| c.isolation = Isolation::Isolate,
                one(fill_item(square(), Fill::Solid(red()))),
            ),
            NATIVE,
        ),
        // text, images, paths
        row("text from a glyph run", one(glyphs(Vec::new())), NATIVE),
        row("image", one(image(CornerRadii::ZERO)), NATIVE),
        row(
            "image with circular radii",
            one(image(CornerRadii::uniform(Radius::circular(Px(8.0))))),
            NATIVE,
        ),
        row(
            "image with elliptical radii",
            one(image(elliptical().radii)),
            r(RasterReason::EllipticalRadii),
        ),
        row(
            "path fill, solid",
            one(path_fill(Fill::Solid(red()))),
            NATIVE,
        ),
        row(
            "path fill, two-stop gradient",
            one(path_fill(linear(2, Srgb, Clamp))),
            NATIVE,
        ),
        row(
            "path fill, radial gradient",
            one(path_fill(radial(Clamp))),
            r(RasterReason::RadialGradient),
        ),
        row(
            "path stroke, dashed solid",
            one(path_stroke(Fill::Solid(red()))),
            NATIVE,
        ),
        row(
            "path stroke, conic gradient",
            one(path_stroke(conic(Clamp))),
            r(RasterReason::ConicGradient),
        ),
    ]
}

#[test]
fn every_row_of_the_spike_table_matches() {
    for row in rows() {
        let list = DisplayList::new(row.items)
            .unwrap_or_else(|e| panic!("row {:?} builds an invalid list: {e}", row.feature));
        let decisions = classify_list(&list);
        assert_eq!(
            decisions.get(row.index).copied(),
            Some(row.expect),
            "row: {}",
            row.feature
        );
        assert_eq!(decisions.len(), list.items().len(), "row: {}", row.feature);
    }
}

#[test]
fn standalone_item_classification_agrees_for_non_context_items() {
    for row in rows() {
        let Some(item) = row.items.first() else {
            continue;
        };
        if matches!(item, DisplayItem::PushStackingContext(_)) {
            continue;
        }
        assert_eq!(classify_item(item), row.expect, "row: {}", row.feature);
    }
}

#[test]
fn pop_items_share_the_decision_of_their_push() {
    let items = context(
        |c| c.filters = vec![Filter::Blur(Px(1.0))],
        one(fill_item(square(), Fill::Solid(red()))),
    );
    let list = DisplayList::new(items).expect("balanced");
    assert_eq!(
        classify_list(&list),
        vec![
            r(RasterReason::Filter),
            r(RasterReason::InsideRasterGroup),
            r(RasterReason::Filter),
        ]
    );
}

#[test]
fn everything_inside_a_raster_scope_is_rasterised_and_the_scope_ends_at_its_pop() {
    let mut items = clip(ClipShape::Path(triangle()));
    items.insert(1, fill_item(square(), Fill::Solid(red())));
    items.insert(
        2,
        DisplayItem::PushClip(PushClipItem {
            node: NodeId(2),
            shape: ClipShape::Rect(rect()),
        }),
    );
    items.insert(3, DisplayItem::PopClip(PopClipItem { node: NodeId(2) }));
    items.push(fill_item(square(), Fill::Solid(red())));
    let list = DisplayList::new(items).expect("balanced");
    let inside = r(RasterReason::InsideRasterGroup);
    assert_eq!(
        classify_list(&list),
        vec![
            r(RasterReason::PathClip),
            inside,
            inside,
            inside,
            r(RasterReason::PathClip),
            NATIVE
        ]
    );
}

#[test]
fn a_native_context_leaves_its_children_to_their_own_rules() {
    let items = context(
        |_| {},
        vec![
            fill_item(square(), linear(3, ColorSpace::Srgb, Repeat::Clamp)),
            fill_item(square(), Fill::Solid(red())),
        ],
    );
    let list = DisplayList::new(items).expect("balanced");
    assert_eq!(classify_list(&list), vec![NATIVE, NATIVE, NATIVE, NATIVE]);
}

/// Pins the current rules for two cases the T04 spike never ran against real GPUI output:
/// dashed borders over circular radii, and a wide-gamut (Display P3) solid colour. The table
/// above only covers dashed borders on square corners and sRGB colours. T09 verifies both
/// against the GPUI backend; if GPUI paints either differently from CSS, these expectations
/// change with the rule.
///
/// A dashed border over rounded corners goes to the raster: GPUI's shader lays its dashes out
/// around the perimeter with the spacing changing from side to side, where Chrome keeps one
/// spacing the whole way round, so the same count puts the dashes in different places.
#[test]
fn unverified_by_the_spike_dashed_circular_border_and_display_p3_fill() {
    let p3 = Rgba::display_p3(1.0, 0.0, 0.0, 1.0);
    let dashed_round = border(chrome_dash_rounded(), dashed(red()), dashed(red()));
    assert_eq!(
        classify_item(&dashed_round),
        r(RasterReason::UnsupportedBorderStyle)
    );
    // GPUI measures the corners on the outer edge and gets one dash more than Chrome here.
    let miscounted = border(per_corner_circular(), dashed(red()), dashed(red()));
    assert_eq!(
        classify_item(&miscounted),
        r(RasterReason::UnsupportedBorderStyle)
    );
    let dashed_round_p3 = border(chrome_dash_rounded(), dashed(p3), dashed(p3));
    assert_eq!(
        classify_item(&dashed_round_p3),
        r(RasterReason::UnsupportedBorderStyle)
    );
    let dashed_elliptical = border(elliptical(), dashed(red()), dashed(red()));
    assert_eq!(
        classify_item(&dashed_elliptical),
        r(RasterReason::EllipticalRadii)
    );
    assert_eq!(classify_fill(&Fill::Solid(p3)), NATIVE);
    assert_eq!(
        classify_item(&fill_item(per_corner_circular(), Fill::Solid(p3))),
        NATIVE
    );
}

#[test]
fn a_blend_mode_rasterises_its_enclosing_stacking_context() {
    let blended = context(
        |c| c.blend_mode = BlendMode::Multiply,
        one(fill_item(square(), Fill::Solid(red()))),
    );
    let mut children = one(fill_item(square(), Fill::Solid(red())));
    children.extend(blended);
    // A plain z-index context: native on its own, but it is the blend's backdrop.
    let items = context(|_| {}, children);
    let list = DisplayList::new(items).expect("balanced");
    let decisions = classify_list(&list);
    assert_eq!(decisions.first(), Some(&r(RasterReason::BlendMode)));
    assert_eq!(
        decisions.get(2),
        Some(&r(RasterReason::InsideRasterGroup)),
        "the blending context is drawn inside its group"
    );
}

#[test]
fn a_backdrop_filter_reads_up_to_the_nearest_backdrop_root() {
    let frosted = context(
        |c| c.backdrop_filters = vec![Filter::Blur(Px(4.0))],
        one(fill_item(square(), Fill::Solid(red()))),
    );
    // A transformed context is not a backdrop root, so the faded one around it is the group.
    let moved = context(
        |c| c.transform = Transform::Affine(Affine2::translate(1.0, 0.0)),
        frosted,
    );
    let items = context(
        |c| c.opacity = Opacity::new(1.0),
        context(|c| c.opacity = Opacity::new(0.99), moved),
    );
    let list = DisplayList::new(items).expect("balanced");
    let decisions = classify_list(&list);
    assert_eq!(
        decisions.first(),
        Some(&Decision::Native),
        "the outer context is not needed"
    );
    assert_eq!(decisions.get(1), Some(&r(RasterReason::GroupOpacity)));
    assert_eq!(decisions.get(2), Some(&r(RasterReason::InsideRasterGroup)));
}

#[test]
fn a_blend_with_no_enclosing_context_keeps_its_own_decision() {
    let items = context(
        |c| c.blend_mode = BlendMode::Screen,
        one(fill_item(square(), Fill::Solid(red()))),
    );
    let list = DisplayList::new(items).expect("balanced");
    assert_eq!(
        classify_list(&list).first(),
        Some(&r(RasterReason::BlendMode))
    );
}
