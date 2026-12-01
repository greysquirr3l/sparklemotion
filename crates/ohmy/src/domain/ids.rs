//! Identifiers carried by display items and the resource table.

/// Identifies the document node an item was built from, for hit-testing and debugging.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct NodeId(pub u64);

/// Identifies a font or image in the [`ResourceTable`](super::resources::ResourceTable).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ResourceId(pub u64);

/// Identifies one glyph inside a font.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct GlyphId(pub u32);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_order_and_compare_by_value() {
        assert!(NodeId(1) < NodeId(2));
        assert_eq!(ResourceId(7), ResourceId(7));
        assert_ne!(GlyphId(1), GlyphId(2));
    }
}
