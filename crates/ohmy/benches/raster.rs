//! What the CPU rasteriser costs for the borders GPUI's quad does not draw as Chrome does.
//!
//! Dotted borders, and dashed borders under 3px or with another dash count than Chrome, go to
//! the rasteriser. Its output is cached by content, so this is paid when such a border first
//! paints or changes, not every frame. A solid border of the same box, which the rasteriser
//! draws as one ring, is the reference.
//!
//! Run with:
//!
//! ```text
//! cargo bench -p ohmy --features raster-effects --bench raster
//! ```

use criterion::{Criterion, criterion_group, criterion_main};
use ohmy::adapters::primary::paint::{RasterKey, RasterPort as _, RasterRequest};
use ohmy::adapters::secondary::raster::TinySkiaRasterizer;
use ohmy::domain::border::{BorderItem, BorderSide, BorderStyle};
use ohmy::domain::classifier::RasterReason;
use ohmy::domain::color::Rgba;
use ohmy::domain::display_list::DisplayList;
use ohmy::domain::geometry::{CornerRadii, Px, Radius, Rect, RoundedRect, Scale};
use ohmy::domain::ids::NodeId;
use ohmy::domain::item::DisplayItem;
use ohmy::domain::resources::ResourceTable;

/// A 320 by 200 box with a border of `style` and `width` on every side.
const fn border(style: BorderStyle, width: f32, radius: f32) -> DisplayItem {
    let side = BorderSide {
        width: Px(width),
        style,
        color: Rgba::srgb(0.2, 0.2, 0.2, 1.0),
    };
    DisplayItem::Border(BorderItem {
        node: NodeId(1),
        shape: RoundedRect::new(
            Rect::from_xywh(0.0, 0.0, 320.0, 200.0),
            CornerRadii::uniform(Radius::circular(Px(radius))),
        ),
        top: side,
        right: side,
        bottom: side,
        left: side,
    })
}

fn rasterize(c: &mut Criterion) {
    let cases = [
        ("solid_2px", BorderStyle::Solid, 2.0, 0.0),
        ("dashed_2px", BorderStyle::Dashed, 2.0, 0.0),
        ("dotted_2px", BorderStyle::Dotted, 2.0, 0.0),
        ("dotted_6px_round_dots", BorderStyle::Dotted, 6.0, 0.0),
        ("dashed_2px_rounded", BorderStyle::Dashed, 2.0, 16.0),
    ];
    let resources = ResourceTable::new();
    let bounds = Rect::from_xywh(0.0, 0.0, 320.0, 200.0);
    let mut group = c.benchmark_group("raster_border_320x200");
    for scale in [1.0_f32, 2.0] {
        let Ok(scale_value) = Scale::new(scale) else {
            continue;
        };
        for (name, style, width, radius) in cases {
            let items = vec![border(style, width, radius)];
            let key = RasterKey::new(
                &items,
                &resources,
                bounds.origin,
                scale_value,
                RasterReason::UnsupportedBorderStyle,
            );
            let Ok(list) = DisplayList::new(items) else {
                eprintln!("the {name} border does not make a display list");
                std::process::exit(1);
            };
            let request = RasterRequest {
                items: &list,
                resources: &resources,
                reason: RasterReason::UnsupportedBorderStyle,
                bounds,
                scale: scale_value,
                key,
            };
            group.bench_function(format!("{name}_at_{scale}x"), |b| {
                b.iter(|| TinySkiaRasterizer::new().rasterize(&request));
            });
        }
    }
    group.finish();
}

criterion_group!(benches, rasterize);
criterion_main!(benches);
