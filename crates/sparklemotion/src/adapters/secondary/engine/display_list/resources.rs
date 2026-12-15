//! The resource table of one build, deduplicated by content.
//!
//! Parley hands out one font blob per face and Blitz one image blob per `<img>`, so two
//! `<img>` elements with the same source (or two fonts registered from the same file) arrive as
//! two blobs with equal bytes. The builder hashes the bytes and gives equal bytes one
//! [`ResourceId`]. A hash match is confirmed byte for byte, so a collision cannot merge two
//! different resources.
//!
//! The domain wants font and pixel bytes as `Arc<[u8]>` and the engine holds them in its own
//! blob type, so each blob is copied once. The [`BlobCache`] keeps that copy and its hash while
//! the document's builds keep using the blob, which turns a build into a lookup per distinct
//! font or image instead of a copy of every system font a page touches (an emoji font is over
//! 100 MB).
//!
//! Growth: after each build the cache drops the entries that build did not use, so an image the
//! page replaced or a font it stopped using is freed by the next build. What stays is one copy
//! of everything the last build referenced, which can be large (a system emoji font copy is held
//! for as long as the page shows an emoji) and is held per document. A document that is built
//! once and kept holds those copies until it is dropped.

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use super::font_meta::{self, FontFacts};
use crate::domain::ids::ResourceId;
use crate::domain::resources::{FontData, ImageData, Resource, ResourceTable};

/// The two kinds of resource a build can add.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Font,
    Image,
}

/// Why a resource was not added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Refused {
    /// The table already holds as many image bytes as the budget allows.
    Budget,
    /// The domain rejected the bytes (empty, or pixels that do not match the size).
    Invalid,
}

/// The bytes and content hash of an engine blob, copied once.
#[derive(Debug, Clone)]
struct Cached {
    hash: u64,
    bytes: Arc<[u8]>,
    /// What the file says about itself; read for fonts only.
    facts: Option<Arc<FontFacts>>,
}

/// Copies of the engine's font and image blobs, kept between builds of one document.
#[derive(Debug, Default)]
pub(in crate::adapters::secondary::engine) struct BlobCache {
    entries: HashMap<(Kind, u64, u32), Cached>,
}

fn content_hash(kind: Kind, a: u32, b: u32, bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    (kind, a, b).hash(&mut hasher);
    bytes.hash(&mut hasher);
    hasher.finish()
}

impl BlobCache {
    fn get(&mut self, key: (Kind, u64, u32), dims: (u32, u32), bytes: &[u8]) -> Cached {
        self.entries
            .entry(key)
            .or_insert_with(|| Cached {
                hash: content_hash(key.0, dims.0, dims.1, bytes),
                bytes: Arc::from(bytes),
                facts: (key.0 == Kind::Font).then(|| Arc::new(font_meta::read(bytes, key.2))),
            })
            .clone()
    }
}

/// Builds the [`ResourceTable`] of one display list.
#[derive(Debug)]
pub(super) struct Resources<'c> {
    table: ResourceTable,
    cache: &'c RefCell<BlobCache>,
    /// Content hash to the ids that have it.
    by_hash: HashMap<u64, Vec<ResourceId>>,
    /// Blob identity to the id its content got.
    by_blob: HashMap<(Kind, u64, u32), ResourceId>,
    /// The facts of each font in the table, for turning a run's coordinates into axis values.
    facts: HashMap<ResourceId, Arc<FontFacts>>,
    image_bytes: usize,
    image_budget: usize,
}

impl<'c> Resources<'c> {
    /// A table whose images may total `image_budget` bytes. Fonts are not counted: the host's
    /// fonts and the web fonts the engine admitted are already bounded where they are loaded.
    pub(super) fn new(image_budget: usize, cache: &'c RefCell<BlobCache>) -> Self {
        Self {
            table: ResourceTable::new(),
            cache,
            by_hash: HashMap::new(),
            by_blob: HashMap::new(),
            facts: HashMap::new(),
            image_bytes: 0,
            image_budget,
        }
    }

    /// The finished table. The blob cache keeps only the copies this build used, so a replaced
    /// image or a font the page stopped using is dropped after the next build and the cache
    /// cannot grow past what one build references.
    pub(super) fn into_table(self) -> ResourceTable {
        self.cache
            .borrow_mut()
            .entries
            .retain(|key, _| self.by_blob.contains_key(key));
        self.table
    }

    /// A font file and the index of the face inside it. `blob_id` identifies the engine's blob.
    pub(super) fn font(
        &mut self,
        blob_id: u64,
        face_index: u32,
        bytes: &[u8],
    ) -> Result<ResourceId, Refused> {
        let key = (Kind::Font, blob_id, face_index);
        if let Some(id) = self.by_blob.get(&key) {
            return Ok(*id);
        }
        let cached = self.cache.borrow_mut().get(key, (face_index, 0), bytes);
        let same = |table: &ResourceTable, id: ResourceId| {
            table.font(id).is_some_and(|f| {
                f.face_index == face_index
                    && (Arc::ptr_eq(f.bytes(), &cached.bytes) || f.bytes() == &cached.bytes)
            })
        };
        let id = if let Some(id) = self.find(cached.hash, same) {
            id
        } else {
            let metadata = cached.facts.as_ref().map_or_default(|f| f.metadata.clone());
            let font = FontData::with_metadata(Arc::clone(&cached.bytes), face_index, metadata)
                .map_err(|_| Refused::Invalid)?;
            self.add(cached.hash, Resource::Font(font))
        };
        if let Some(facts) = cached.facts {
            self.facts.entry(id).or_insert(facts);
        }
        self.by_blob.insert(key, id);
        Ok(id)
    }

    /// What the font file says about itself, for a font this table holds.
    pub(super) fn font_facts(&self, id: ResourceId) -> Option<&Arc<FontFacts>> {
        self.facts.get(&id)
    }

    /// A decoded RGBA8 image.
    pub(super) fn image(
        &mut self,
        blob_id: u64,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<ResourceId, Refused> {
        let key = (Kind::Image, blob_id, 0);
        if let Some(id) = self.by_blob.get(&key) {
            return Ok(*id);
        }
        if !self.cache.borrow().entries.contains_key(&key) {
            // Content already in the table is reused without a copy. Anything else is charged to
            // the budget before its bytes are copied, so a blob the budget cannot hold is refused
            // without being duplicated first.
            let hash = content_hash(Kind::Image, width, height, pixels);
            let known = self.find(hash, |table, id| {
                matches!(
                    table.image(id),
                    Some(ImageData::Rgba8 { width: w, height: h, pixels: p })
                        if *w == width && *h == height && p.as_ref() == pixels
                )
            });
            if let Some(id) = known {
                self.by_blob.insert(key, id);
                return Ok(id);
            }
            if self.image_bytes.saturating_add(pixels.len()) > self.image_budget {
                return Err(Refused::Budget);
            }
        }
        let cached = self.cache.borrow_mut().get(key, (width, height), pixels);
        let same = |table: &ResourceTable, id: ResourceId| {
            matches!(
                table.image(id),
                Some(ImageData::Rgba8 { width: w, height: h, pixels: p })
                    if *w == width && *h == height
                        && (Arc::ptr_eq(p, &cached.bytes) || p == &cached.bytes)
            )
        };
        let id = if let Some(id) = self.find(cached.hash, same) {
            id
        } else {
            self.charge(cached.bytes.len())?;
            let image = ImageData::rgba8(width, height, Arc::clone(&cached.bytes))
                .map_err(|_| Refused::Invalid)?;
            self.add(cached.hash, Resource::Image(image))
        };
        self.by_blob.insert(key, id);
        Ok(id)
    }

    fn find(
        &self,
        hash: u64,
        same: impl Fn(&ResourceTable, ResourceId) -> bool,
    ) -> Option<ResourceId> {
        self.by_hash
            .get(&hash)?
            .iter()
            .copied()
            .find(|id| same(&self.table, *id))
    }

    const fn charge(&mut self, len: usize) -> Result<(), Refused> {
        let total = self.image_bytes.saturating_add(len);
        if total > self.image_budget {
            return Err(Refused::Budget);
        }
        self.image_bytes = total;
        Ok(())
    }

    fn add(&mut self, hash: u64, resource: Resource) -> ResourceId {
        let id = self.table.insert(resource);
        self.by_hash.entry(hash).or_default().push(id);
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(budget: usize, cache: &RefCell<BlobCache>) -> Resources<'_> {
        Resources::new(budget, cache)
    }

    #[test]
    fn equal_bytes_in_different_blobs_share_one_id() {
        let cache = RefCell::default();
        let mut r = table(1 << 20, &cache);
        let a = r.font(1, 0, b"fontbytes").expect("adds");
        let b = r.font(2, 0, b"fontbytes").expect("dedupes");
        let c = r.font(3, 0, b"other").expect("adds");
        let d = r.font(4, 1, b"fontbytes").expect("another face");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_ne!(a, d);
        assert_eq!(r.into_table().len(), 3);
    }

    #[test]
    fn images_dedupe_on_size_and_pixels() {
        let cache = RefCell::default();
        let mut r = table(1 << 20, &cache);
        let px = [1_u8, 2, 3, 4];
        let a = r.image(1, 1, 1, &px).expect("adds");
        let b = r.image(2, 1, 1, &px).expect("dedupes");
        assert_eq!(a, b);
        assert_eq!(r.into_table().len(), 1);
    }

    #[test]
    fn the_image_budget_refuses_new_bytes_but_not_known_ones_and_never_counts_fonts() {
        let cache = RefCell::default();
        let mut r = table(4, &cache);
        let a = r.image(1, 1, 1, &[1, 2, 3, 4]).expect("fits");
        assert_eq!(r.image(2, 1, 1, &[5, 6, 7, 8]), Err(Refused::Budget));
        assert_eq!(r.image(3, 1, 1, &[1, 2, 3, 4]), Ok(a));
        assert!(r.font(4, 0, &[0; 100]).is_ok());
    }

    #[test]
    fn bad_pixel_buffers_are_refused() {
        let cache = RefCell::default();
        let mut r = table(1 << 20, &cache);
        assert_eq!(r.image(1, 2, 2, &[0; 4]), Err(Refused::Invalid));
    }

    #[test]
    fn an_image_the_budget_cannot_hold_is_refused_before_it_is_copied() {
        let cache = RefCell::default();
        let mut r = table(3, &cache);
        assert_eq!(r.image(1, 1, 1, &[1, 2, 3, 4]), Err(Refused::Budget));
        assert!(cache.borrow().entries.is_empty(), "nothing was copied");
    }

    #[test]
    fn the_cache_drops_blobs_the_last_build_did_not_use() {
        let cache = RefCell::default();
        let mut r = table(1 << 20, &cache);
        r.image(1, 1, 1, &[1, 2, 3, 4]).expect("adds");
        r.font(2, 0, b"font").expect("adds");
        drop(r.into_table());
        assert_eq!(cache.borrow().entries.len(), 2);
        let mut r = table(1 << 20, &cache);
        r.font(2, 0, b"font").expect("adds");
        drop(r.into_table());
        assert_eq!(
            cache.borrow().entries.len(),
            1,
            "the replaced image is gone"
        );
    }

    #[test]
    fn a_blob_is_copied_once_across_builds() {
        let cache = RefCell::default();
        let first = {
            let mut r = table(1 << 20, &cache);
            let id = r.font(9, 0, b"font").expect("adds");
            r.into_table().font(id).expect("font").bytes().clone()
        };
        let second = {
            let mut r = table(1 << 20, &cache);
            let id = r.font(9, 0, b"font").expect("adds");
            r.into_table().font(id).expect("font").bytes().clone()
        };
        assert!(Arc::ptr_eq(&first, &second));
    }
}
