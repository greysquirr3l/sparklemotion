//! Raster output kept between frames, keyed by what it draws.
//!
//! GPUI's sprite atlas keeps every image it is given until `Window::drop_image` removes it, and a
//! `RenderImage` gets a fresh id each time one is made. A raster made again for unchanged content
//! therefore costs a CPU rasterisation and a new atlas tile, and an animated raster that is never
//! dropped grows graphics memory by its own size every frame (about 1 MB a frame in the T04
//! spike).
//!
//! Entries are kept under a budget of count and bytes. An entry the current frame used is never
//! evicted, because it is on screen; the rest go least recently used first. An evicted image is
//! not dropped from the atlas at once: it is handed back at the start of the next frame, after the
//! frame that may still refer to it has been presented.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::RenderImage;

use crate::domain::geometry::{Point, Rect};
use crate::domain::item::DisplayItem;
use crate::domain::resources::{Resource, ResourceTable};

use super::RasterKey;
use super::images;

/// How much raster output the cache keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Budget {
    /// Most entries kept.
    pub(super) entries: usize,
    /// Most pixel bytes kept, counted as GPUI holds them (4 bytes a device pixel).
    pub(super) bytes: usize,
}

impl Budget {
    /// Room for a page of a few hundred clipped elements, such as a periodic table of hexagons
    /// at 2x with every cell hovered once, plus a few window-sized blurs.
    pub(super) const DEFAULT: Self = Self {
        entries: 512,
        bytes: 64 * 1024 * 1024,
    };
}

/// A raster ready to paint.
#[derive(Debug, Clone)]
pub(super) struct Placed {
    /// GPUI's image, the same `Arc` on every hit.
    pub(super) image: Arc<RenderImage>,
    /// Where the pixels go, in document CSS pixels.
    pub(super) rect: Rect,
}

#[derive(Debug)]
struct Entry {
    image: Arc<RenderImage>,
    /// Where the pixels go, relative to the origin the key was measured from, so content that
    /// moved is placed where it is now.
    offset: Rect,
    bytes: usize,
    last_used: u64,
    /// The fonts and images the key names by address; holding them keeps the address theirs.
    _pins: Vec<Arc<[u8]>>,
}

/// Raster output keyed by [`RasterKey`].
#[derive(Debug)]
pub(super) struct RasterCache {
    entries: HashMap<RasterKey, Entry>,
    budget: Budget,
    bytes: usize,
    frame: u64,
    retired: Vec<Arc<RenderImage>>,
    hits: u64,
}

impl Default for RasterCache {
    fn default() -> Self {
        Self::new(Budget::DEFAULT)
    }
}

impl RasterCache {
    /// An empty cache that keeps at most `budget`.
    pub(super) fn new(budget: Budget) -> Self {
        Self {
            entries: HashMap::new(),
            budget,
            bytes: 0,
            frame: 0,
            retired: Vec::new(),
            hits: 0,
        }
    }

    /// Starts a frame. Returns the images evicted during the previous frame; that frame has been
    /// presented, so the caller can now drop them from the atlas.
    pub(super) fn begin_frame(&mut self) -> Vec<Arc<RenderImage>> {
        self.frame = self.frame.saturating_add(1);
        std::mem::take(&mut self.retired)
    }

    /// The raster kept for `key`, placed for content measured from `origin`.
    pub(super) fn get(&mut self, key: RasterKey, origin: Point) -> Option<Placed> {
        let entry = self.entries.get_mut(&key)?;
        entry.last_used = self.frame;
        self.hits = self.hits.saturating_add(1);
        Some(Placed {
            image: Arc::clone(&entry.image),
            rect: moved(entry.offset, origin.x.get(), origin.y.get()),
        })
    }

    /// Keeps `image`, which goes at `rect`, for content measured from `origin`. `pins` are the
    /// resource bytes the key names by address.
    pub(super) fn insert(
        &mut self,
        key: RasterKey,
        image: Arc<RenderImage>,
        rect: Rect,
        origin: Point,
        pins: Vec<Arc<[u8]>>,
    ) -> Placed {
        let bytes = image.as_bytes(0).map_or(0, <[u8]>::len);
        let entry = Entry {
            image: Arc::clone(&image),
            offset: moved(rect, -origin.x.get(), -origin.y.get()),
            bytes,
            last_used: self.frame,
            _pins: pins,
        };
        if let Some(old) = self.entries.insert(key, entry) {
            self.bytes = self.bytes.saturating_sub(old.bytes);
            self.retired.push(old.image);
        }
        self.bytes = self.bytes.saturating_add(bytes);
        Placed { image, rect }
    }

    /// Ends a frame: evicts entries this frame did not use, least recently used first, until the
    /// cache fits its budget.
    pub(super) fn end_frame(&mut self) {
        if !self.over_budget() {
            return;
        }
        let mut stale: Vec<(u64, RasterKey)> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.last_used < self.frame)
            .map(|(key, entry)| (entry.last_used, *key))
            .collect();
        stale.sort_unstable_by_key(|(used, _)| *used);
        for (_, key) in stale {
            if !self.over_budget() {
                break;
            }
            if let Some(entry) = self.entries.remove(&key) {
                self.bytes = self.bytes.saturating_sub(entry.bytes);
                self.retired.push(entry.image);
            }
        }
    }

    fn over_budget(&self) -> bool {
        self.entries.len() > self.budget.entries || self.bytes > self.budget.bytes
    }

    /// Entries kept now.
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    /// Pixel bytes kept now.
    pub(super) const fn bytes(&self) -> usize {
        self.bytes
    }

    /// Requests answered from the cache over its lifetime.
    pub(super) const fn hits(&self) -> u64 {
        self.hits
    }

    /// Every image kept now, for tests that look the images up in GPUI's atlas.
    #[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
    pub(super) fn images(&self) -> Vec<Arc<RenderImage>> {
        self.entries
            .values()
            .map(|entry| Arc::clone(&entry.image))
            .collect()
    }
}

/// The bytes of every font and image `items` refer to, which a [`RasterKey`] names by address.
pub(super) fn pins(items: &[DisplayItem], resources: &ResourceTable) -> Vec<Arc<[u8]>> {
    items
        .iter()
        .filter_map(DisplayItem::resource)
        .filter_map(|id| match resources.get(id)? {
            Resource::Font(font) => Some(Arc::clone(font.bytes())),
            Resource::Image(image) => Some(Arc::clone(images::bytes_of(image))),
        })
        .collect()
}

fn moved(rect: Rect, dx: f32, dy: f32) -> Rect {
    Rect::from_xywh(
        rect.origin.x.get() + dx,
        rect.origin.y.get() + dy,
        rect.size.width.get(),
        rect.size.height.get(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::geometry::Px;

    fn key(n: u64) -> RasterKey {
        use crate::domain::classifier::RasterReason;
        use crate::domain::fill::{Fill, FillItem};
        use crate::domain::geometry::{RoundedRect, Scale};
        use crate::domain::ids::NodeId;

        #[expect(clippy::cast_precision_loss, reason = "small test numbers")]
        let width = n as f32 + 1.0;
        let item = DisplayItem::Fill(FillItem {
            node: NodeId(1),
            shape: RoundedRect::square(Rect::from_xywh(0.0, 0.0, width, 1.0)),
            fill: Fill::Solid(crate::domain::color::Rgba::BLACK),
        });
        RasterKey::new(
            &[item],
            &ResourceTable::new(),
            Point::default(),
            Scale::IDENTITY,
            RasterReason::Filter,
        )
    }

    /// A `side` x `side` image: `side * side * 4` bytes.
    fn image(side: u32) -> Arc<RenderImage> {
        let frame = image::Frame::new(image::RgbaImage::new(side, side));
        Arc::new(RenderImage::new(vec![frame]))
    }

    fn at(x: f32, y: f32) -> Point {
        Point::new(Px(x), Px(y))
    }

    fn put(cache: &mut RasterCache, n: u64, side: u32) -> Arc<RenderImage> {
        let image = image(side);
        let rect = Rect::from_xywh(0.0, 0.0, 1.0, 1.0);
        cache.insert(key(n), Arc::clone(&image), rect, at(0.0, 0.0), Vec::new());
        image
    }

    #[test]
    fn a_hit_returns_the_same_image_placed_where_the_content_is_now() {
        let mut cache = RasterCache::default();
        cache.begin_frame();
        let made = image(2);
        let rect = Rect::from_xywh(7.0, 8.0, 30.0, 20.0);
        let placed = cache.insert(key(1), Arc::clone(&made), rect, at(10.0, 10.0), Vec::new());
        assert_eq!(placed.rect, rect);

        let Some(hit) = cache.get(key(1), at(110.0, 60.0)) else {
            panic!("kept");
        };
        assert!(Arc::ptr_eq(&hit.image, &made), "no new RenderImage");
        assert_eq!(hit.rect, Rect::from_xywh(107.0, 58.0, 30.0, 20.0));
        assert_eq!(cache.hits(), 1);
        assert!(cache.get(key(2), at(0.0, 0.0)).is_none());
        assert_eq!(cache.bytes(), 2 * 2 * 4);
    }

    #[test]
    fn eviction_is_least_recently_used_and_spares_what_this_frame_drew() {
        let budget = Budget {
            entries: 2,
            bytes: usize::MAX,
        };
        let mut cache = RasterCache::new(budget);
        cache.begin_frame();
        let oldest = put(&mut cache, 1, 1);
        put(&mut cache, 2, 1);
        cache.end_frame();

        cache.begin_frame();
        assert!(cache.get(key(2), at(0.0, 0.0)).is_some());
        put(&mut cache, 3, 1);
        put(&mut cache, 4, 1);
        cache.end_frame();
        // 2, 3 and 4 were drawn this frame, so only 1 can go, even though that leaves the cache
        // over budget until the next frame.
        assert_eq!(cache.len(), 3);
        assert!(cache.get(key(1), at(0.0, 0.0)).is_none());

        let dropped = cache.begin_frame();
        assert_eq!(dropped.len(), 1);
        assert!(
            dropped
                .first()
                .is_some_and(|image| Arc::ptr_eq(image, &oldest))
        );
        assert!(
            cache.begin_frame().is_empty(),
            "each image is handed back once"
        );
    }

    #[test]
    fn eviction_waits_for_the_next_frame_before_handing_images_back() {
        let budget = Budget {
            entries: 1,
            bytes: usize::MAX,
        };
        let mut cache = RasterCache::new(budget);
        cache.begin_frame();
        put(&mut cache, 1, 1);
        cache.end_frame();
        cache.begin_frame();
        put(&mut cache, 2, 1);
        cache.end_frame();
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.begin_frame().len(), 1, "handed back a frame later");
    }

    #[test]
    fn the_byte_budget_bounds_the_cache() {
        let budget = Budget {
            entries: usize::MAX,
            bytes: 3 * 16 * 16 * 4,
        };
        let mut cache = RasterCache::new(budget);
        for n in 0..100 {
            cache.begin_frame();
            put(&mut cache, n, 16);
            cache.end_frame();
            assert!(cache.bytes() <= budget.bytes);
        }
        assert_eq!(cache.len(), 3);
    }

    #[test]
    fn replacing_an_entry_retires_the_old_image() {
        let mut cache = RasterCache::default();
        cache.begin_frame();
        let first = put(&mut cache, 1, 2);
        put(&mut cache, 1, 2);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.bytes(), 2 * 2 * 4);
        let dropped = cache.begin_frame();
        assert!(
            dropped
                .first()
                .is_some_and(|image| Arc::ptr_eq(image, &first))
        );
    }

    #[test]
    fn pins_hold_the_bytes_of_every_resource_the_items_name() {
        use crate::domain::geometry::CornerRadii;
        use crate::domain::ids::NodeId;
        use crate::domain::image::{ImageFit, ImageItem};
        use crate::domain::resources::ImageData;

        let mut table = ResourceTable::new();
        let Ok(data) = ImageData::rgba8(1, 1, vec![0, 0, 0, 255].into()) else {
            panic!("one pixel");
        };
        let id = table.insert(Resource::Image(data.clone()));
        let item = DisplayItem::Image(ImageItem {
            node: NodeId(1),
            resource: id,
            rect: Rect::default(),
            fit: ImageFit::Fill,
            radii: CornerRadii::ZERO,
        });
        let pinned = pins(&[item], &table);
        assert_eq!(pinned.len(), 1);
        assert!(
            pinned
                .first()
                .is_some_and(|bytes| Arc::ptr_eq(bytes, images::bytes_of(&data)))
        );
    }
}
