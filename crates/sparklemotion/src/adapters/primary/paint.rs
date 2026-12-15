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
//! make a frame of unchanged content register no font, decode no image and rasterise nothing.

mod convert;
mod element;
mod fonts;
mod images;
mod item;
mod outlines;
mod painter;
mod rasters;
mod report;

pub use element::DisplayListElement;
pub use painter::{FramePart, PaintStats, Painter};
pub use report::{Degraded, DegradedKind};

use crate::domain::classifier::RasterReason;
use crate::domain::display_list::DisplayList;
use crate::domain::geometry::{Point, Rect, Scale};
use crate::domain::item::DisplayItem;
use crate::domain::resources::{ImageData, Resource, ResourceTable};

/// What the paint backend needs from a rasteriser: pixels for a part of a display list that GPUI
/// cannot draw.
///
/// The rasteriser is a secondary adapter (`raster-effects`), so the port speaks domain types
/// only. The painter turns the pixels into a GPUI image.
///
/// ```
/// use sparklemotion::adapters::primary::paint::{RasterOutput, RasterPort, RasterRequest};
/// use sparklemotion::domain::resources::ImageData;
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
/// The painter computes it from the content of the subtree and keeps the pixels made for it,
/// so the same content is not drawn again. The content is hashed relative to the area the
/// request covers, so a subtree that moves without changing shape keeps its key and the pixels
/// are moved rather than drawn again.
///
/// Resource ids are assigned per table, so the key covers the fonts and images the items refer
/// to by the identity of their bytes, not by id. Whoever keeps pixels under a key must also
/// keep those bytes alive, or the address could be reused for other bytes.
///
/// ```
/// use sparklemotion::adapters::primary::paint::RasterKey;
/// use sparklemotion::domain::classifier::RasterReason;
/// use sparklemotion::domain::fill::{Fill, FillItem};
/// use sparklemotion::domain::geometry::{Point, Px, Rect, RoundedRect, Scale};
/// use sparklemotion::domain::ids::NodeId;
/// use sparklemotion::domain::item::DisplayItem;
/// use sparklemotion::domain::resources::ResourceTable;
///
/// let at = |x: f32| {
///     DisplayItem::Fill(FillItem {
///         node: NodeId(1),
///         shape: RoundedRect::square(Rect::from_xywh(x, 0.0, 10.0, 10.0)),
///         fill: Fill::Solid(sparklemotion::domain::color::Rgba::BLACK),
///     })
/// };
/// let table = ResourceTable::new();
/// let key = |x: f32| {
///     let origin = Point::new(Px(x), Px(0.0));
///     RasterKey::new(&[at(x)], &table, origin, Scale::IDENTITY, RasterReason::Filter)
/// };
/// assert_eq!(key(0.0), key(40.0), "moving the content keeps its key");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RasterKey(u64);

impl RasterKey {
    /// The key for the content of `items`, measured from `origin`, at `scale`.
    #[must_use]
    pub fn new(
        items: &[DisplayItem],
        resources: &ResourceTable,
        origin: Point,
        scale: Scale,
        reason: RasterReason,
    ) -> Self {
        let mut hash = crate::domain::hash::content_hash(items, origin);
        for id in items.iter().filter_map(DisplayItem::resource) {
            let identity = match resources.get(id) {
                Some(Resource::Font(font)) => {
                    mix(address(font.bytes()), u64::from(font.face_index))
                }
                Some(Resource::Image(image)) => address(images::bytes_of(image)),
                None => u64::MAX,
            };
            hash = mix(hash, identity);
        }
        hash = mix(hash, u64::from(reason.tag()));
        hash = mix(hash, f64::from(scale.get()).to_bits());
        Self(hash)
    }

    /// The key as a number, for a rasteriser that stores its cache in a map.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// The address of a resource's bytes, which names them while someone holds the `Arc`.
fn address(bytes: &std::sync::Arc<[u8]>) -> u64 {
    u64::try_from(std::sync::Arc::as_ptr(bytes).cast::<u8>().addr()).unwrap_or(u64::MAX)
}

/// One FNV-1a style step over a whole word, so each part moves every bit of the key.
const fn mix(state: u64, value: u64) -> u64 {
    (state ^ value)
        .wrapping_mul(0x0000_0100_0000_01b3)
        .rotate_left(31)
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
