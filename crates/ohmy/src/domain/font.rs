//! What a paint backend needs to know about a face besides its bytes: its family name, weight and
//! style, whether its glyphs carry colour, the variable-font axes, and the synthetic styling a
//! run asks for.
//!
//! GPUI looks a font up by family name, weight and style, and a backend that registers the bytes
//! of a [`FontData`](super::resources::FontData) still has to ask for the right face afterwards.
//! A glyph run says which face it uses (its resource), and these types say how to ask for it and
//! what the shaper added on top.

/// A four byte OpenType tag, such as `wght` or `opsz`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FontTag(pub [u8; 4]);

impl FontTag {
    /// The weight axis.
    pub const WEIGHT: Self = Self(*b"wght");
    /// The width axis.
    pub const WIDTH: Self = Self(*b"wdth");
    /// The slant axis.
    pub const SLANT: Self = Self(*b"slnt");
    /// The italic axis.
    pub const ITALIC: Self = Self(*b"ital");
    /// The optical size axis.
    pub const OPTICAL_SIZE: Self = Self(*b"opsz");
}

/// A value on one variable-font axis, in the axis's own user units (`wght` 700, `wdth` 87.5).
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FontVariation {
    /// The axis.
    pub tag: FontTag,
    /// The value on that axis.
    pub value: f32,
}

/// Whether a face is upright, italic, or slanted.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum FontStyle {
    /// Upright.
    #[default]
    Normal,
    /// A true italic design.
    Italic,
    /// A slanted upright design.
    Oblique {
        /// The slant in degrees, positive leaning right.
        degrees: f32,
    },
}

/// Styling a run asks for that its face does not have, and that the backend should fake.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FontSynthesis {
    /// Draw the glyphs heavier (the face is lighter than the requested weight and has no weight
    /// axis).
    pub embolden: bool,
    /// Skew the glyphs by this many degrees, positive leaning right (the face is upright and the
    /// requested style was italic or oblique).
    pub skew_degrees: Option<f32>,
}

impl FontSynthesis {
    /// No synthetic styling.
    pub const NONE: Self = Self {
        embolden: false,
        skew_degrees: None,
    };

    /// True when neither bold nor skew is synthesized.
    #[must_use]
    pub const fn is_none(&self) -> bool {
        !self.embolden && self.skew_degrees.is_none()
    }
}

/// The facts about a face that identify it to a backend.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FontMetadata {
    /// The family name the font file declares (the typographic family when it has one), which is
    /// the name to register and look the face up by. `None` when the file has no usable name.
    pub family_name: Option<String>,
    /// The face's own weight, 1 to 1000, 400 for regular. For a variable font this is the weight
    /// of its default instance; the weight a run uses is in the run's `variations`.
    pub weight: u16,
    /// The face's own style.
    pub style: FontStyle,
    /// True when the face carries colour glyphs (`COLR`/`CPAL`, `sbix`, `CBDT` or `SVG `). A
    /// backend must not tint such glyphs with the text colour.
    pub is_color: bool,
    /// The default instance of a variable font: one entry per axis. Empty for a static font.
    pub variations: Vec<FontVariation>,
}

impl Default for FontMetadata {
    fn default() -> Self {
        Self {
            family_name: None,
            weight: 400,
            style: FontStyle::Normal,
            is_color: false,
            variations: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_tags_spell_their_opentype_names() {
        let tags = [
            FontTag::WEIGHT,
            FontTag::WIDTH,
            FontTag::SLANT,
            FontTag::ITALIC,
            FontTag::OPTICAL_SIZE,
        ];
        assert_eq!(
            tags.map(|t| t.0),
            [*b"wght", *b"wdth", *b"slnt", *b"ital", *b"opsz"]
        );
    }
}
