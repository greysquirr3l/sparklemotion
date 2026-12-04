//! Painting a domain display list with GPUI's primitives.
//!
//! The engine builds a [`DisplayList`] in CSS paint order; [`Painter`] walks it and issues the
//! matching GPUI paint calls. Stock GPUI draws most of what CSS needs. What it cannot draw
//! (multi-stop and radial gradients, rounded and path clips, group opacity, filters, blend
//! modes, masks, transforms) is decided item by item by [`crate::domain::classifier`] and goes
//! to a [`RasterPort`] when one is attached. Without one, the painter draws the nearest native
//! approximation and reports the loss once per kind through [`Painter::take_report`].
//!
//! A [`Painter`] lives as long as the view that shows the list, because it holds the caches that
//! make a frame of unchanged content register no font and decode no image.

mod convert;
mod element;
mod fonts;
mod images;
mod item;
mod painter;
mod report;

pub use element::DisplayListElement;
pub use painter::{PaintStats, Painter};
pub use report::{Degraded, DegradedKind};

use crate::domain::classifier::RasterReason;
use crate::domain::display_list::DisplayList;
use crate::domain::geometry::{Point, Rect, Scale};
use crate::domain::item::DisplayItem;
use crate::domain::resources::{ImageData, ResourceTable};

/// What the paint backend needs from a rasteriser: pixels for a part of a display list that GPUI
/// cannot draw.
///
/// The rasteriser is a secondary adapter (`raster-effects`), so the port speaks domain types
/// only. The painter turns the pixels into a GPUI image.
///
/// ```
/// use ohmy::adapters::primary::paint::{RasterOutput, RasterPort, RasterRequest};
/// use ohmy::domain::resources::ImageData;
///
/// /// Paints every request as one opaque green pixel stretched over its bounds.
/// struct Green;
///
/// impl RasterPort for Green {
///     fn rasterize(&mut self, request: &RasterRequest<'_>) -> Option<RasterOutput> {
///         let pixels = ImageData::rgba8(1, 1, vec![0, 255, 0, 255].into()).ok()?;
///         Some(RasterOutput { image: pixels, rect: request.bounds })
///     }
/// }
/// ```
pub trait RasterPort {
    /// Rasterises `request.items`. `None` means the rasteriser could not, and the painter draws
    /// nothing for that part.
    fn rasterize(&mut self, request: &RasterRequest<'_>) -> Option<RasterOutput>;
}

/// A key that identifies what a raster request draws.
///
/// The paint side computes it from the content of the subtree, so a rasteriser can reuse the
/// pixels it made for the same content instead of drawing them again. The content is hashed
/// relative to the area the request covers, so a subtree that moves without changing shape
/// keeps its key and the pixels can be moved rather than drawn again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RasterKey(u64);

impl RasterKey {
    /// The key for the content of `items` at `scale`.
    #[must_use]
    pub fn new(items: &[DisplayItem], origin: Point, scale: Scale, reason: RasterReason) -> Self {
        let mut hash = crate::domain::hash::content_hash(items, origin);
        hash ^= u64::from(reason.tag()) << 56;
        hash ^= f64::from(scale.get()).to_bits();
        Self(hash)
    }

    /// The key as a number, for a rasteriser that stores its cache in a map.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// One part of a display list handed to the rasteriser.
#[derive(Debug)]
pub struct RasterRequest<'a> {
    /// The items to rasterise: one primitive, or a clip or stacking context with everything
    /// inside it. Coordinates are document CSS pixels.
    pub items: &'a DisplayList,
    /// The fonts and images the items refer to.
    pub resources: &'a ResourceTable,
    /// Why GPUI could not draw the items.
    pub reason: RasterReason,
    /// The area the items cover, in document CSS pixels, before any effect grows it.
    pub bounds: Rect,
    /// Device pixels per CSS pixel.
    pub scale: Scale,
    /// The key that identifies this content, for a rasteriser that caches.
    pub key: RasterKey,
}

/// Pixels produced by the rasteriser.
#[derive(Debug, Clone, PartialEq)]
pub struct RasterOutput {
    /// Straight-alpha RGBA pixels ([`ImageData::Rgba8`]); an encoded image is decoded first.
    pub image: ImageData,
    /// Where the pixels go, in document CSS pixels.
    pub rect: Rect,
}

#[cfg(test)]
mod tests;
