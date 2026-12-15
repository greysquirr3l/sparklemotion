//! The raster workloads `tests/raster_budget.rs` and `benches/raster.rs` both measure.
//!
//! Each is a display list over one dialog-sized area, built by hand, with the reason the
//! painter would send it to the CPU rasteriser. Sharing the builders keeps the test that guards
//! the frame budget and the benchmark that tracks it on the same workloads.

use sparklemotion::domain::classifier::RasterReason;
use sparklemotion::domain::clip::{ClipShape, PopClipItem, PushClipItem};
use sparklemotion::domain::color::Rgba;
use sparklemotion::domain::fill::{Fill, FillItem};
use sparklemotion::domain::geometry::{Point, Px, Rect, RoundedRect, Size};
use sparklemotion::domain::ids::NodeId;
use sparklemotion::domain::item::DisplayItem;
use sparklemotion::domain::path::{Path, PathCommand};
use sparklemotion::domain::stacking::{
    BlendMode, Filter, Isolation, Opacity, PopStackingContextItem, PushStackingContextItem,
    Transform,
};

/// The node every item belongs to.
const N: NodeId = NodeId(1);

/// The area the workloads cover, in CSS pixels: a panel of the size a dialog has.
pub const BOUNDS: Rect = Rect {
    origin: Point {
        x: Px(0.0),
        y: Px(0.0),
    },
    size: Size {
        width: Px(600.0),
        height: Px(400.0),
    },
};

/// A workload: its name, the items to rasterize and why they need the rasteriser.
pub type Workload = (&'static str, Vec<DisplayItem>, RasterReason);

/// A solid fill over the whole area.
const fn fill() -> DisplayItem {
    DisplayItem::Fill(FillItem {
        node: N,
        shape: RoundedRect::square(BOUNDS),
        fill: Fill::Solid(Rgba::srgb(0.2, 0.4, 0.8, 1.0)),
    })
}

/// A hexagon covering the area, as a `clip-path: polygon()` does.
fn hexagon() -> Path {
    let (w, h) = (600.0_f32, 400.0_f32);
    let points = [
        (w * 0.5, 0.0),
        (w, h * 0.25),
        (w, h * 0.75),
        (w * 0.5, h),
        (0.0, h * 0.75),
        (0.0, h * 0.25),
    ];
    let mut commands: Vec<PathCommand> = points
        .iter()
        .enumerate()
        .map(|(i, (x, y))| {
            let at = Point::new(Px(*x), Px(*y));
            if i == 0 {
                PathCommand::MoveTo(at)
            } else {
                PathCommand::LineTo(at)
            }
        })
        .collect();
    commands.push(PathCommand::Close);
    Path { commands }
}

/// A stacking context over the area, with the filters given.
fn context(filters: Vec<Filter>, backdrop_filters: Vec<Filter>) -> Vec<DisplayItem> {
    let mut item = PushStackingContextItem::plain(N, BOUNDS);
    item.opacity = Opacity::OPAQUE;
    item.transform = Transform::Identity;
    item.filters = filters;
    item.backdrop_filters = backdrop_filters;
    item.blend_mode = BlendMode::Normal;
    item.isolation = Isolation::Auto;
    vec![
        DisplayItem::PushStackingContext(item),
        fill(),
        DisplayItem::PopStackingContext(PopStackingContextItem { node: N }),
    ]
}

/// A stacking context with a backdrop filter, over the content it filters.
///
/// The backdrop filter has to sit inside a backdrop root: a context that bounds what the filter
/// reads, which the rasteriser finds by looking for an enclosing context that is not simply
/// opaque. The root here is a group at 99% opacity, which is a backdrop root.
fn backdrop_context() -> Vec<DisplayItem> {
    let mut root = PushStackingContextItem::plain(N, BOUNDS);
    root.opacity = Opacity::new(0.99);
    let mut inner = PushStackingContextItem::plain(N, BOUNDS);
    inner.backdrop_filters = vec![Filter::Blur(Px(16.0))];
    vec![
        DisplayItem::PushStackingContext(root),
        fill(),
        DisplayItem::PushStackingContext(inner),
        fill(),
        DisplayItem::PopStackingContext(PopStackingContextItem { node: N }),
        DisplayItem::PopStackingContext(PopStackingContextItem { node: N }),
    ]
}

/// The raster workloads, each with the part it rasterizes and why.
///
/// A blurred element whose blur or content changes every frame cannot be cached, so each frame
/// of such an animation costs one of these: "a blurred group" and "a blurred backdrop" are the
/// per-frame price of animating a blur.
#[must_use]
pub fn workloads() -> Vec<Workload> {
    let clipped = vec![
        DisplayItem::PushClip(PushClipItem {
            node: N,
            shape: ClipShape::Path(hexagon()),
        }),
        fill(),
        DisplayItem::PopClip(PopClipItem { node: N }),
    ];
    vec![
        ("a plain fill", vec![fill()], RasterReason::Filter),
        ("a clipped hexagon", clipped, RasterReason::PathClip),
        (
            "a blurred group",
            context(vec![Filter::Blur(Px(16.0))], Vec::new()),
            RasterReason::Filter,
        ),
        (
            "a blurred backdrop",
            backdrop_context(),
            RasterReason::BackdropFilter,
        ),
    ]
}
