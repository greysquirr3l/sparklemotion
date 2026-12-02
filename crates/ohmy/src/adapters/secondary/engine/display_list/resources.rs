//! The resource table of one build, deduplicated by content.
//!
//! Parley hands out one font blob per face and Blitz one image blob per `<img>`, so two
//! `<img>` elements with the same source (or two fonts registered from the same file) arrive as
//! two blobs with equal bytes. The builder hashes the bytes once per blob and gives equal bytes
//! one [`ResourceId`]. A hash match is confirmed byte for byte, so a collision cannot merge
//! two different resources.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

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
    /// The table already holds as many bytes as the budget allows.
    Budget,
    /// The domain rejected the bytes (empty, or pixels that do not match the size).
    Invalid,
}

/// Builds the [`ResourceTable`] of one display list.
#[derive(Debug)]
pub(super) struct Resources {
    table: ResourceTable,
    /// Content hash to the ids that have it.
    by_hash: HashMap<u64, Vec<ResourceId>>,
    /// Blob identity to the id its content got, so a blob is hashed once per build.
    by_blob: HashMap<(Kind, u64, u32), ResourceId>,
    bytes: usize,
    budget: usize,
}

fn content_hash(kind: Kind, a: u32, b: u32, bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    (kind, a, b).hash(&mut hasher);
    bytes.hash(&mut hasher);
    hasher.finish()
}

impl Resources {
    pub(super) fn new(budget: usize) -> Self {
        Self {
            table: ResourceTable::new(),
            by_hash: HashMap::new(),
            by_blob: HashMap::new(),
            bytes: 0,
            budget,
        }
    }

    pub(super) fn into_table(self) -> ResourceTable {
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
        let hash = content_hash(Kind::Font, face_index, 0, bytes);
        let same = |table: &ResourceTable, id: ResourceId| {
            table
                .font(id)
                .is_some_and(|f| f.face_index == face_index && f.bytes().as_ref() == bytes)
        };
        let id = if let Some(id) = self.find(hash, same) {
            id
        } else {
            self.charge(bytes.len())?;
            let font = FontData::new(Arc::from(bytes), face_index).map_err(|_| Refused::Invalid)?;
            self.add(hash, Resource::Font(font))
        };
        self.by_blob.insert(key, id);
        Ok(id)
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
        let hash = content_hash(Kind::Image, width, height, pixels);
        let same = |table: &ResourceTable, id: ResourceId| {
            matches!(
                table.image(id),
                Some(ImageData::Rgba8 { width: w, height: h, pixels: p })
                    if *w == width && *h == height && p.as_ref() == pixels
            )
        };
        let id = if let Some(id) = self.find(hash, same) {
            id
        } else {
            self.charge(pixels.len())?;
            let image =
                ImageData::rgba8(width, height, Arc::from(pixels)).map_err(|_| Refused::Invalid)?;
            self.add(hash, Resource::Image(image))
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
        let total = self.bytes.saturating_add(len);
        if total > self.budget {
            return Err(Refused::Budget);
        }
        self.bytes = total;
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

    #[test]
    fn equal_bytes_in_different_blobs_share_one_id() {
        let mut r = Resources::new(1 << 20);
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
        let mut r = Resources::new(1 << 20);
        let px = [1_u8, 2, 3, 4];
        let a = r.image(1, 1, 1, &px).expect("adds");
        let b = r.image(2, 1, 1, &px).expect("dedupes");
        assert_eq!(a, b);
        assert_eq!(r.into_table().len(), 1);
    }

    #[test]
    fn the_budget_refuses_new_bytes_but_not_known_ones() {
        let mut r = Resources::new(8);
        let a = r.font(1, 0, b"12345678").expect("fits");
        assert_eq!(r.font(2, 0, b"abcdefgh"), Err(Refused::Budget));
        assert_eq!(r.font(3, 0, b"12345678"), Ok(a));
    }

    #[test]
    fn bad_pixel_buffers_are_refused() {
        let mut r = Resources::new(1 << 20);
        assert_eq!(r.image(1, 2, 2, &[0; 4]), Err(Refused::Invalid));
    }
}
