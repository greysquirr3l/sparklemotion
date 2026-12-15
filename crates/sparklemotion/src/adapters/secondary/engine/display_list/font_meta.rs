//! What a font file says about itself: family name, weight, style, colour glyph tables and the
//! variable-font axes. Read once per font blob and kept with the blob (see
//! [`BlobCache`](super::resources::BlobCache)).
//!
//! Font bytes come from the document, so every read goes through `read-fonts`, which checks
//! bounds. A file that does not parse yields the defaults (no family, weight 400, upright) and no
//! axes, and a run that needs axis values from such a font reports
//! [`DiagnosticKind::FontSynthesisDropped`](super::diagnostics::DiagnosticKind).

use read_fonts::tables::os2::SelectionFlags;
use read_fonts::types::Tag;
use read_fonts::{FontRef, TableProvider};

use crate::domain::font::{FontMetadata, FontStyle, FontTag, FontVariation};

/// Tables whose presence means the face has colour glyphs.
const COLOR_TABLES: [&[u8; 4]; 4] = [b"COLR", b"sbix", b"CBDT", b"SVG "];
/// The slant used when a face is marked oblique and does not say by how much.
const DEFAULT_OBLIQUE_DEGREES: f32 = 14.0;

/// One variable-font axis, with the map that turns a user value into a normalized coordinate.
#[derive(Debug, Clone)]
struct Axis {
    tag: FontTag,
    min: f32,
    default: f32,
    max: f32,
    /// `avar` segment map as `(from, to)` pairs of normalized coordinates, ascending.
    segments: Vec<(f32, f32)>,
}

/// The metadata of one face and the axes needed to read a run's coordinates.
#[derive(Debug, Clone, Default)]
pub(super) struct FontFacts {
    pub(super) metadata: FontMetadata,
    axes: Vec<Axis>,
}

fn f2dot14(raw: i16) -> f32 {
    f32::from(raw) / 16384.0
}

const fn tag_bytes(tag: Tag) -> [u8; 4] {
    tag.to_be_bytes()
}

/// Reads the facts of face `face_index` in `bytes`; defaults when the file does not parse.
pub(super) fn read(bytes: &[u8], face_index: u32) -> FontFacts {
    let Ok(font) = FontRef::from_index(bytes, face_index) else {
        return FontFacts::default();
    };
    let axes = read_axes(&font);
    let variations = axes
        .iter()
        .map(|a| FontVariation {
            tag: a.tag,
            value: a.default,
        })
        .collect();
    let (weight, style) = weight_and_style(&font);
    FontFacts {
        metadata: FontMetadata {
            family_name: family_name(&font),
            weight,
            style,
            is_color: COLOR_TABLES
                .iter()
                .any(|t| font.table_data(Tag::new(t)).is_some()),
            variations,
        },
        axes,
    }
}

fn read_axes(font: &FontRef<'_>) -> Vec<Axis> {
    let Ok(fvar) = font.fvar() else {
        return Vec::new();
    };
    let Ok(records) = fvar.axes() else {
        return Vec::new();
    };
    let mut maps: Vec<Vec<(f32, f32)>> = Vec::new();
    if let Ok(avar) = font.avar() {
        for map in avar.axis_segment_maps().iter().flatten() {
            maps.push(
                map.axis_value_maps()
                    .iter()
                    .map(|m| (m.from_coordinate().to_f32(), m.to_coordinate().to_f32()))
                    .collect(),
            );
        }
    }
    records
        .iter()
        .enumerate()
        .map(|(i, r)| Axis {
            tag: FontTag(tag_bytes(r.axis_tag())),
            min: r.min_value().to_f32(),
            default: r.default_value().to_f32(),
            max: r.max_value().to_f32(),
            segments: maps.get(i).cloned().unwrap_or_default(),
        })
        .collect()
}

/// The typographic family (name id 16) when the file has one, else the family (id 1).
///
/// Records are tried English first: Windows US English, then Unicode, then Macintosh English,
/// then any other Windows or Macintosh Roman record. Older Apple faces (Helvetica, Times, Skia)
/// carry Macintosh records only, which is the name the system and GPUI know them by.
fn family_name(font: &FontRef<'_>) -> Option<String> {
    const WINDOWS_US_ENGLISH: u16 = 0x0409;
    const MAC_ROMAN: u16 = 0;
    const MAC_ENGLISH: u16 = 0;
    let name = font.name().ok()?;
    let data = name.string_data();
    let rank = |platform: u16, encoding: u16, language: u16| match (platform, encoding, language) {
        (3, _, WINDOWS_US_ENGLISH) => Some(0),
        (0, _, _) => Some(1),
        (1, MAC_ROMAN, MAC_ENGLISH) => Some(2),
        (3, _, _) => Some(3),
        (1, MAC_ROMAN, _) => Some(4),
        _ => None,
    };
    let find = |id: u16| {
        name.name_record()
            .iter()
            .filter(|r| r.name_id().to_u16() == id)
            .filter_map(|r| {
                let order = rank(r.platform_id(), r.encoding_id(), r.language_id())?;
                let s = r.string(data).ok()?.to_string();
                (!s.trim().is_empty()).then_some((order, s))
            })
            .min_by_key(|(order, _)| *order)
            .map(|(_, s)| s)
    };
    find(16).or_else(|| find(1))
}

fn weight_and_style(font: &FontRef<'_>) -> (u16, FontStyle) {
    let Ok(os2) = font.os2() else {
        return (400, FontStyle::Normal);
    };
    let weight = match os2.us_weight_class() {
        0 => 400,
        w => w.min(1000),
    };
    let selection = os2.fs_selection();
    let angle = font.post().map_or(0.0, |p| -p.italic_angle().to_f32());
    let style = if selection.contains(SelectionFlags::ITALIC) {
        FontStyle::Italic
    } else if selection.contains(SelectionFlags::OBLIQUE) || angle > 0.0 {
        FontStyle::Oblique {
            degrees: if angle > 0.0 {
                angle
            } else {
                DEFAULT_OBLIQUE_DEGREES
            },
        }
    } else {
        FontStyle::Normal
    };
    (weight, style)
}

impl FontFacts {
    /// The axis values a run was shaped with, from its normalized coordinates (2.14 fixed point,
    /// one per axis in `fvar` order). Axes at their default are left out. `None` when the
    /// coordinates do not match this font's axes, so the caller can report them as dropped.
    pub(super) fn variations(&self, coords: &[i16]) -> Option<Vec<FontVariation>> {
        if coords.iter().all(|c| *c == 0) {
            return Some(Vec::new());
        }
        if coords.len() != self.axes.len() {
            return None;
        }
        Some(
            self.axes
                .iter()
                .zip(coords)
                .filter(|(_, c)| **c != 0)
                .map(|(axis, c)| FontVariation {
                    tag: axis.tag,
                    value: axis.user_value(f2dot14(*c)),
                })
                .collect(),
        )
    }
}

impl Axis {
    /// The user value for a normalized coordinate: undo the `avar` map, then the piecewise linear
    /// normalization around the default.
    fn user_value(&self, normalized: f32) -> f32 {
        let linear = self.unmap(normalized);
        let value = if linear < 0.0 {
            self.default + linear * (self.default - self.min)
        } else {
            self.default + linear * (self.max - self.default)
        };
        // A coordinate that went through 2.14 rounding is off by up to about 0.03 units on a
        // 100 to 900 axis, so a weight of 700 would otherwise come back as 700.0156.
        (value * 10.0).round() / 10.0
    }

    fn unmap(&self, to: f32) -> f32 {
        for pair in self.segments.windows(2) {
            if let [(from_lo, to_lo), (from_hi, to_hi)] = *pair
                && to >= to_lo
                && to <= to_hi
            {
                let span = to_hi - to_lo;
                return if span.abs() < f32::EPSILON {
                    from_lo
                } else {
                    from_lo + (from_hi - from_lo) * (to - to_lo) / span
                };
            }
        }
        to
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(segments: Vec<(f32, f32)>) -> Axis {
        Axis {
            tag: FontTag::WEIGHT,
            min: 100.0,
            default: 400.0,
            max: 900.0,
            segments,
        }
    }

    #[test]
    fn a_file_that_is_not_a_font_reads_as_the_defaults() {
        let facts = read(b"not a font", 0);
        assert_eq!(facts.metadata, FontMetadata::default());
        assert_eq!(facts.variations(&[0, 0]), Some(Vec::new()));
        assert_eq!(facts.variations(&[8192]), None);
    }

    /// Helvetica and Skia ship with Macintosh name records only; Hoefler Text has Windows ones.
    #[cfg(target_os = "macos")]
    #[test]
    fn family_names_come_from_macintosh_records_too() {
        let read_file = |path: &str| std::fs::read(path).expect("a macOS system font");
        let helvetica = read(&read_file("/System/Library/Fonts/Helvetica.ttc"), 0);
        assert_eq!(helvetica.metadata.family_name.as_deref(), Some("Helvetica"));
        let skia = read(&read_file("/System/Library/Fonts/Supplemental/Skia.ttf"), 0);
        assert_eq!(skia.metadata.family_name.as_deref(), Some("Skia"));
    }

    #[test]
    fn normalized_coordinates_become_user_values_around_the_default() {
        let a = axis(Vec::new());
        assert_eq!(a.user_value(1.0), 900.0);
        assert_eq!(a.user_value(0.6), 700.0);
        assert_eq!(a.user_value(-1.0), 100.0);
        assert_eq!(a.user_value(0.0), 400.0);
    }

    #[test]
    fn an_avar_map_is_undone_before_the_user_value_is_computed() {
        // The font maps normalized 0.5 to 0.8: a run at coordinate 0.8 asked for 0.5, 650.
        let a = axis(vec![(-1.0, -1.0), (0.0, 0.0), (0.5, 0.8), (1.0, 1.0)]);
        assert_eq!(a.user_value(0.8), 650.0);
        assert_eq!(a.user_value(1.0), 900.0);
    }

    #[test]
    fn only_axes_off_their_default_are_listed() {
        let facts = FontFacts {
            metadata: FontMetadata::default(),
            axes: vec![
                axis(Vec::new()),
                Axis {
                    tag: FontTag::WIDTH,
                    min: 75.0,
                    default: 100.0,
                    max: 125.0,
                    segments: Vec::new(),
                },
            ],
        };
        let listed = facts.variations(&[0, 16384]).expect("matches");
        assert_eq!(
            listed,
            vec![FontVariation {
                tag: FontTag::WIDTH,
                value: 125.0
            }]
        );
    }
}
