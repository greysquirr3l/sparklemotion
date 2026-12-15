//! The CPU rasteriser for the paint GPUI cannot draw, built on tiny-skia.
//!
//! The painter hands it one part of a display list at a time (a primitive, or a clip or stacking
//! context with everything inside it) and gets back straight-alpha pixels covering the area the
//! part paints. The painter owns the cache, so this adapter is a pure function of the request.
//!
//! A part holding something this rasteriser does not draw yet (colour-font text, box shadows,
//! images, content a 3D transform puts behind the viewer, a filter under a skew or uneven
//! scale), or a blend or backdrop filter whose backdrop lies outside the part, is refused with
//! `None`, so the painter falls back to its native approximation for the whole part instead
//! of showing it with pieces missing.

mod draw;
mod filter;
mod image;
mod project;
mod shader;
mod shapes;
mod text;

use crate::adapters::primary::paint::{RasterOutput, RasterPort, RasterRequest};

/// The largest raster drawn, in device pixels: 4096 x 4096, 64 MiB of RGBA, the same budget the
/// painter's raster cache holds. A part that would need more is refused rather than truncated.
const MAX_PIXELS: u64 = 4096 * 4096;

/// A [`RasterPort`] that draws with tiny-skia on the CPU.
///
/// ```
/// use sparklemotion::adapters::primary::paint::{RasterKey, RasterPort, RasterRequest};
/// use sparklemotion::adapters::secondary::raster::TinySkiaRasterizer;
/// use sparklemotion::domain::classifier::RasterReason;
/// use sparklemotion::domain::color::Rgba;
/// use sparklemotion::domain::display_list::DisplayList;
/// use sparklemotion::domain::fill::{Fill, FillItem};
/// use sparklemotion::domain::geometry::{Rect, RoundedRect, Scale};
/// use sparklemotion::domain::ids::NodeId;
/// use sparklemotion::domain::item::DisplayItem;
/// use sparklemotion::domain::resources::{ImageData, ResourceTable};
///
/// let square = Rect::from_xywh(0.0, 0.0, 4.0, 4.0);
/// let items = vec![DisplayItem::Fill(FillItem {
///     node: NodeId(1),
///     shape: RoundedRect::square(square),
///     fill: Fill::Solid(Rgba::BLACK),
/// })];
/// let resources = ResourceTable::new();
/// let key = RasterKey::new(&items, &resources, square.origin, Scale::IDENTITY, RasterReason::Filter);
/// let list = DisplayList::new(items).unwrap();
/// let request = RasterRequest {
///     items: &list,
///     resources: &resources,
///     reason: RasterReason::Filter,
///     bounds: square,
///     scale: Scale::IDENTITY,
///     key,
/// };
/// let output = TinySkiaRasterizer::new().rasterize(&request).unwrap();
/// assert_eq!(output.rect, square);
/// assert!(matches!(output.image, ImageData::Rgba8 { width: 4, height: 4, .. }));
/// ```
#[derive(Debug, Default, Clone, Copy)]
pub struct TinySkiaRasterizer;

impl TinySkiaRasterizer {
    /// A rasteriser.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl RasterPort for TinySkiaRasterizer {
    fn rasterize(&mut self, request: &RasterRequest<'_>) -> Option<RasterOutput> {
        draw::part(
            request.items.items(),
            request.resources,
            request.scale.get(),
            MAX_PIXELS,
        )
    }
}

#[cfg(test)]
mod tests;
