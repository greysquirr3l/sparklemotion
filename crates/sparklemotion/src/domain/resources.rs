//! Font and image bytes keyed by [`ResourceId`], so a backend registers each one once.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::font::{FontMetadata, FontStyle, FontVariation};
use super::ids::ResourceId;

/// Failure to build a resource from untrusted bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ResourceError {
    /// The byte buffer is empty.
    #[error("resource bytes are empty")]
    Empty,
    /// Width or height is zero.
    #[error("image dimensions must be non-zero")]
    ZeroDimension,
    /// The pixel buffer length is not `width * height * 4`.
    #[error("pixel buffer length does not match the image dimensions")]
    PixelLengthMismatch,
    /// The table's next-id counter does not match its entries, so a later insert could
    /// overwrite an existing resource.
    #[error("resource table counter is not past the highest resource id")]
    InconsistentCounter,
}

/// A font file (TrueType, OpenType, or a collection).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "RawFont", into = "RawFont"))]
pub struct FontData {
    /// Index of the face inside a collection, zero for a single font.
    pub face_index: u32,
    /// The family name the file declares, the name a backend registers the face under.
    pub family_name: Option<String>,
    /// The face's own weight, 1 to 1000 (see [`FontMetadata::weight`]).
    pub weight: u16,
    /// The face's own style.
    pub style: FontStyle,
    /// True when the face has colour glyphs, which must not be tinted with the text colour.
    pub is_color: bool,
    /// The default instance of a variable font, one entry per axis; empty for a static font.
    pub variations: Vec<FontVariation>,
    bytes: Arc<[u8]>,
}

impl FontData {
    /// Wraps font file bytes.
    ///
    /// # Errors
    ///
    /// Returns [`ResourceError::Empty`] for an empty buffer.
    pub fn new(bytes: Arc<[u8]>, face_index: u32) -> Result<Self, ResourceError> {
        Self::with_metadata(bytes, face_index, FontMetadata::default())
    }

    /// Wraps font file bytes together with what is known about the face.
    ///
    /// # Errors
    ///
    /// Returns [`ResourceError::Empty`] for an empty buffer.
    pub fn with_metadata(
        bytes: Arc<[u8]>,
        face_index: u32,
        metadata: FontMetadata,
    ) -> Result<Self, ResourceError> {
        if bytes.is_empty() {
            Err(ResourceError::Empty)
        } else {
            Ok(Self {
                face_index,
                family_name: metadata.family_name,
                weight: metadata.weight,
                style: metadata.style,
                is_color: metadata.is_color,
                variations: metadata.variations,
                bytes,
            })
        }
    }

    /// The font file bytes.
    #[must_use]
    pub const fn bytes(&self) -> &Arc<[u8]> {
        &self.bytes
    }
}

/// Serde shape for [`FontData`]; deserializing re-runs the validation.
#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
struct RawFont {
    face_index: u32,
    #[serde(flatten)]
    metadata: FontMetadata,
    bytes: Arc<[u8]>,
}

#[cfg(feature = "serde")]
impl TryFrom<RawFont> for FontData {
    type Error = ResourceError;
    fn try_from(raw: RawFont) -> Result<Self, Self::Error> {
        Self::with_metadata(raw.bytes, raw.face_index, raw.metadata)
    }
}

#[cfg(feature = "serde")]
impl From<FontData> for RawFont {
    fn from(font: FontData) -> Self {
        Self {
            face_index: font.face_index,
            metadata: FontMetadata {
                family_name: font.family_name,
                weight: font.weight,
                style: font.style,
                is_color: font.is_color,
                variations: font.variations,
            },
            bytes: font.bytes,
        }
    }
}

/// An encoded image format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ImageFormat {
    /// PNG.
    Png,
    /// JPEG.
    Jpeg,
    /// GIF.
    Gif,
    /// WebP.
    WebP,
}

/// Image bytes, either still encoded or decoded to pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "RawImage", into = "RawImage"))]
pub enum ImageData {
    /// A file in an encoded format, decoded by the backend.
    Encoded {
        /// The format of `bytes`.
        format: ImageFormat,
        /// The file bytes.
        bytes: Arc<[u8]>,
    },
    /// Straight-alpha RGBA, 8 bits per channel, row-major.
    Rgba8 {
        /// Width in pixels.
        width: u32,
        /// Height in pixels.
        height: u32,
        /// `width * height * 4` bytes.
        pixels: Arc<[u8]>,
    },
}

impl ImageData {
    /// Wraps an encoded image file.
    ///
    /// # Errors
    ///
    /// Returns [`ResourceError::Empty`] for an empty buffer.
    pub fn encoded(format: ImageFormat, bytes: Arc<[u8]>) -> Result<Self, ResourceError> {
        if bytes.is_empty() {
            Err(ResourceError::Empty)
        } else {
            Ok(Self::Encoded { format, bytes })
        }
    }

    /// Wraps decoded RGBA pixels.
    ///
    /// # Errors
    ///
    /// Returns [`ResourceError::ZeroDimension`] for a zero width or height and
    /// [`ResourceError::PixelLengthMismatch`] when the buffer is not `width * height * 4` bytes.
    pub fn rgba8(width: u32, height: u32, pixels: Arc<[u8]>) -> Result<Self, ResourceError> {
        if width == 0 || height == 0 {
            return Err(ResourceError::ZeroDimension);
        }
        let expected = u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|n| n.checked_mul(4));
        if expected == u64::try_from(pixels.len()).ok() {
            Ok(Self::Rgba8 {
                width,
                height,
                pixels,
            })
        } else {
            Err(ResourceError::PixelLengthMismatch)
        }
    }
}

/// Serde shape for [`ImageData`]; deserializing re-runs the validation.
#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
enum RawImage {
    Encoded {
        format: ImageFormat,
        bytes: Arc<[u8]>,
    },
    Rgba8 {
        width: u32,
        height: u32,
        pixels: Arc<[u8]>,
    },
}

#[cfg(feature = "serde")]
impl TryFrom<RawImage> for ImageData {
    type Error = ResourceError;
    fn try_from(raw: RawImage) -> Result<Self, Self::Error> {
        match raw {
            RawImage::Encoded { format, bytes } => Self::encoded(format, bytes),
            RawImage::Rgba8 {
                width,
                height,
                pixels,
            } => Self::rgba8(width, height, pixels),
        }
    }
}

#[cfg(feature = "serde")]
impl From<ImageData> for RawImage {
    fn from(data: ImageData) -> Self {
        match data {
            ImageData::Encoded { format, bytes } => Self::Encoded { format, bytes },
            ImageData::Rgba8 {
                width,
                height,
                pixels,
            } => Self::Rgba8 {
                width,
                height,
                pixels,
            },
        }
    }
}

/// A resource a display item refers to by id.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Resource {
    /// A font file.
    Font(FontData),
    /// An image.
    Image(ImageData),
}

/// All resources of a display list. Ids are assigned in insertion order, so a build that
/// inserts in the same order yields the same ids.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "RawTable", into = "RawTable"))]
pub struct ResourceTable {
    entries: BTreeMap<ResourceId, Resource>,
    next: u64,
}

impl ResourceTable {
    /// An empty table.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            next: 0,
        }
    }

    /// Adds a resource and returns its new id.
    pub fn insert(&mut self, resource: Resource) -> ResourceId {
        let id = ResourceId(self.next);
        self.next = self.next.saturating_add(1);
        self.entries.insert(id, resource);
        id
    }

    /// Looks a resource up.
    #[must_use]
    pub fn get(&self, id: ResourceId) -> Option<&Resource> {
        self.entries.get(&id)
    }

    /// The font behind an id, or `None` if the id is missing or names an image.
    #[must_use]
    pub fn font(&self, id: ResourceId) -> Option<&FontData> {
        match self.get(id)? {
            Resource::Font(font) => Some(font),
            Resource::Image(_) => None,
        }
    }

    /// The image behind an id, or `None` if the id is missing or names a font.
    #[must_use]
    pub fn image(&self, id: ResourceId) -> Option<&ImageData> {
        match self.get(id)? {
            Resource::Image(image) => Some(image),
            Resource::Font(_) => None,
        }
    }

    /// True when the table holds a resource with this id.
    #[must_use]
    pub fn contains(&self, id: ResourceId) -> bool {
        self.entries.contains_key(&id)
    }

    /// The resources in id order.
    pub fn iter(&self) -> impl Iterator<Item = (ResourceId, &Resource)> {
        self.entries.iter().map(|(id, r)| (*id, r))
    }

    /// The number of resources.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when the table holds nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Serde shape for [`ResourceTable`]; deserializing re-checks the id counter.
#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
struct RawTable {
    entries: BTreeMap<ResourceId, Resource>,
    next: u64,
}

#[cfg(feature = "serde")]
impl TryFrom<RawTable> for ResourceTable {
    type Error = ResourceError;
    fn try_from(raw: RawTable) -> Result<Self, Self::Error> {
        // `insert` hands out ids from the counter, so it must sit above every key. A smaller
        // counter would let the next insert overwrite a live resource.
        let past_highest = raw
            .entries
            .keys()
            .next_back()
            .map_or(0, |id| id.0.saturating_add(1));
        if raw.next >= past_highest {
            Ok(Self {
                entries: raw.entries,
                next: raw.next,
            })
        } else {
            Err(ResourceError::InconsistentCounter)
        }
    }
}

#[cfg(feature = "serde")]
impl From<ResourceTable> for RawTable {
    fn from(table: ResourceTable) -> Self {
        Self {
            entries: table.entries,
            next: table.next,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(n: usize) -> Arc<[u8]> {
        vec![7_u8; n].into()
    }

    #[test]
    fn rejects_empty_and_mismatched_buffers() {
        assert_eq!(FontData::new(bytes(0), 0), Err(ResourceError::Empty));
        assert_eq!(
            ImageData::encoded(ImageFormat::Png, bytes(0)),
            Err(ResourceError::Empty)
        );
        assert_eq!(
            ImageData::rgba8(0, 2, bytes(0)),
            Err(ResourceError::ZeroDimension)
        );
        assert_eq!(
            ImageData::rgba8(2, 2, bytes(15)),
            Err(ResourceError::PixelLengthMismatch)
        );
        assert!(ImageData::rgba8(2, 2, bytes(16)).is_ok());
    }

    #[test]
    fn huge_dimensions_do_not_overflow() {
        assert_eq!(
            ImageData::rgba8(u32::MAX, u32::MAX, bytes(4)),
            Err(ResourceError::PixelLengthMismatch)
        );
    }

    #[test]
    fn ids_are_sequential_and_kinds_are_checked() {
        let mut table = ResourceTable::new();
        let font = FontData::new(bytes(4), 0).map(Resource::Font);
        let image = ImageData::rgba8(1, 1, bytes(4)).map(Resource::Image);
        let (Ok(font), Ok(image)) = (font, image) else {
            panic!("valid resources");
        };
        let f = table.insert(font);
        let i = table.insert(image);
        assert_eq!((f, i), (ResourceId(0), ResourceId(1)));
        assert!(table.font(f).is_some() && table.image(f).is_none());
        assert!(table.image(i).is_some() && table.font(i).is_none());
        assert!(table.get(ResourceId(9)).is_none());
        assert_eq!(table.len(), 2);
        assert_eq!(table.iter().count(), 2);
        assert!(!table.is_empty());
    }
}
