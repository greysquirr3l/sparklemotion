//! Finding the GPUI font for a glyph run's face.
//!
//! The engine shapes text itself (Parley), so a glyph run carries glyph ids of one exact face:
//! the bytes and the index in the resource table. GPUI paints a glyph id in a `FontId`, and finds
//! a `FontId` only by family name, weight and style, among the system fonts and the fonts
//! registered through `TextSystem::add_fonts`. Two faces of a family can share a weight and a
//! style (Hoefler Text's text and ornament faces), GPUI skips faces without an `m` glyph, and
//! `resolve_font` falls back to a default font instead of failing. So a lookup is only trusted
//! after a check: GPUI must map a set of probe characters to the same glyph ids as the face's own
//! `cmap`. When the face's own weight and style give a different face, the other weights and
//! styles of the family are tried; when none matches, the face is unresolved and its runs are
//! not painted, because glyph ids of one face drawn in another are garbage.
//!
//! A face whose family GPUI already lists (a system font, or one registered earlier) is looked up
//! in place, which avoids copying large system fonts such as the colour emoji font. Any other
//! face is registered once. GPUI registers only the first face of a font collection held in
//! memory, so a document font that is a later face of a collection cannot be matched.
//!
//! Known gap: a document font that shares its family name with an installed font is checked
//! against the installed one, and stays unresolved when their glyphs differ.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{
    Font, FontFeatures, FontId, FontStyle as GpuiFontStyle, FontWeight, SharedString, TextRun,
    Window, px,
};
use read_fonts::{FontRef, TableProvider as _};
use skrifa::instance::Size;
use skrifa::{
    FontRef as SkrifaFont, GlyphId as SkrifaGlyphId, MetadataProvider as _, Tag as SkrifaTag,
};

use crate::domain::font::{FontStyle, FontTag, FontVariation};
use crate::domain::resources::FontData;

/// Characters a face is checked with, one at a time so no ligature applies. Latin letters and
/// digits cover most faces; Arabic-Indic digits and punctuation, Hebrew, kana, Han and emoji
/// cover faces without Latin. Arabic letters are left out because a letter shaped alone takes
/// its isolated form, which need not be the `cmap` glyph. Only characters the face's `cmap` has
/// are used.
const PROBES: &str = "HMWamogx05.,٠١٢٣،؟אבגあア漢字😀🎉";

/// The fewest probe characters a check needs before it is trusted.
const MIN_PROBES: usize = 2;

/// A face GPUI can draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Resolved {
    /// GPUI's id for the face.
    pub(super) id: FontId,
    /// True when the face has colour glyphs, drawn with `paint_emoji` and never tinted.
    pub(super) is_color: bool,
    /// True when GPUI's face has the advances the run's variable-font axis values give, so the
    /// glyphs are drawn at those values (true when the run sets none).
    pub(super) variations_applied: bool,
}

/// What a run asks of its face besides the face itself.
#[derive(Debug, Clone, Copy)]
pub(super) struct Instance<'a> {
    /// The run's axis values.
    pub(super) variations: &'a [FontVariation],
    /// The run's font size in CSS pixels, at which advances are compared.
    pub(super) size: f32,
}

/// A face (bytes and index) and the axis values and size asked of it, so each instance of a
/// variable face is resolved once.
type Key = (usize, u32, Box<[([u8; 4], u32)]>, u32);

#[derive(Debug)]
struct Entry {
    // Keeps the keyed address alive.
    _bytes: Arc<[u8]>,
    resolved: Option<Resolved>,
}

/// Faces resolved so far, keyed by the identity of their bytes and the face index.
#[derive(Debug, Default)]
pub(super) struct FontRegistry {
    entries: HashMap<Key, Entry>,
    known_families: Option<HashSet<String>>,
    registrations: u64,
}

impl FontRegistry {
    /// The GPUI font for a face, registering its bytes on first use if GPUI does not know the
    /// family. `None` when GPUI has no face with the same glyphs; the answer is cached, so a
    /// face is tried once.
    pub(super) fn resolve(
        &mut self,
        window: &Window,
        face: &FontData,
        instance: Instance<'_>,
    ) -> Option<Resolved> {
        let variations: Box<[([u8; 4], u32)]> = instance
            .variations
            .iter()
            .map(|v| (v.tag.0, v.value.to_bits()))
            .collect();
        // Advances are compared at the run's size, so only an instance with axis values is keyed
        // by it.
        let size = if variations.is_empty() {
            0
        } else {
            instance.size.to_bits()
        };
        let key = (
            Arc::as_ptr(face.bytes()).cast::<u8>().addr(),
            face.face_index,
            variations,
            size,
        );
        if let Some(entry) = self.entries.get(&key) {
            return entry.resolved;
        }
        let resolved = self.find(window, face, instance);
        self.entries.insert(
            key,
            Entry {
                _bytes: Arc::clone(face.bytes()),
                resolved,
            },
        );
        resolved
    }

    /// How many faces have been registered with GPUI's text system over the registry's lifetime.
    #[must_use]
    pub(super) const fn registrations(&self) -> u64 {
        self.registrations
    }

    /// Looks the face up in place first: some system families (Times) are not in GPUI's family
    /// list but still resolve, and copying them in would waste memory. Registers the bytes only
    /// when that fails and GPUI does not already list the family.
    fn find(
        &mut self,
        window: &Window,
        face: &FontData,
        instance: Instance<'_>,
    ) -> Option<Resolved> {
        let family = face.family_name.as_deref()?;
        let expected = expected_glyphs(face)?;
        let weight = requested_weight(instance.variations);
        let id = if let Some(id) = lookup(window, family, face, weight, &expected) {
            id
        } else {
            let text = window.text_system();
            let known = self
                .known_families
                .get_or_insert_with(|| text.all_font_names().into_iter().collect());
            if known.contains(family) {
                return None;
            }
            // GPUI keeps the bytes for the life of the process, so the copy is made once per
            // face.
            let bytes: Cow<'static, [u8]> = Cow::Owned(face.bytes().to_vec());
            text.add_fonts(vec![bytes]).ok()?;
            self.registrations = self.registrations.saturating_add(1);
            *known = text.all_font_names().into_iter().collect();
            lookup(window, family, face, weight, &expected)?
        };
        let variations_applied = instance.variations.is_empty()
            || lookup(window, family, face, None, &expected).is_some_and(|default| {
                same_change(window, (id, default), face, instance, &expected)
            });
        Some(Resolved {
            id,
            is_color: face.is_color,
            variations_applied,
        })
    }
}

/// The first of the family's faces in GPUI that has the expected glyphs, trying `weight` first
/// when given.
fn lookup(
    window: &Window,
    family: &str,
    face: &FontData,
    weight: Option<u16>,
    expected: &[(char, u32)],
) -> Option<FontId> {
    let text = window.text_system();
    let fonts = candidates(family, face, weight);
    let by_family = fonts.iter().find_map(|font| {
        let id = text.resolve_font(font);
        let found = text.get_font_for_id(id)?;
        (found.family == font.family && same_glyphs(window, font, id, expected)).then_some(id)
    });
    by_family.or_else(|| by_fallback(window, fonts.first()?, expected))
}

/// The run's `wght` axis value as a GPUI weight. GPUI cannot set an axis, but on macOS a variable
/// system family (San Francisco) lists its named weights as faces, so asking for the weight can
/// find the instance the run was shaped with.
fn requested_weight(variations: &[FontVariation]) -> Option<u16> {
    let weight = variations
        .iter()
        .rev()
        .find(|v| v.tag == FontTag::WEIGHT)?
        .value
        .clamp(1.0, 1000.0);
    // Inside 1..=1000 after the clamp, so one of these is found.
    (1..=1000_u16).find(|w| f32::from(*w) >= weight.round())
}

/// True when GPUI draws the run's axis values, axis by axis:
///
/// - `wght`: GPUI's face `ids.0` differs from its default-weight face `ids.1` the way the run's
///   weight differs from the face's default weight, with the other axes held: the probe letters'
///   advances change by about the same ratio. A face GPUI knows only at its default (a
///   document's variable font) gives a ratio of 1 and is reported.
/// - `opsz` equal to the font size: on macOS CoreText applies that optical size by itself, which
///   is also why advances are compared as ratios.
/// - Any other axis away from its default: GPUI has no way to set it.
fn same_change(
    window: &Window,
    (id, default): (FontId, FontId),
    face: &FontData,
    instance: Instance<'_>,
    expected: &[(char, u32)],
) -> bool {
    let Ok(font) = SkrifaFont::from_index(face.bytes(), face.face_index) else {
        return false;
    };
    let axes = font.axes();
    let automatic_optical_size =
        |v: &FontVariation| cfg!(target_os = "macos") && (v.value - instance.size).abs() <= 0.5;
    let unsupported = instance.variations.iter().any(|v| {
        v.tag != FontTag::WEIGHT
            && !(v.tag == FontTag::OPTICAL_SIZE && automatic_optical_size(v))
            && axes
                .get_by_tag(SkrifaTag::new(&v.tag.0))
                .is_some_and(|axis| (axis.default_value() - v.value).abs() > f32::EPSILON)
    });
    if unsupported {
        return false;
    }
    let settings = |with_weight: bool| {
        instance
            .variations
            .iter()
            .filter(move |v| with_weight || v.tag != FontTag::WEIGHT)
            .map(|v| (SkrifaTag::new(&v.tag.0), v.value))
    };
    let location = axes.location(settings(true));
    let held = axes.location(settings(false));
    let size = Size::new(instance.size);
    let asked = font.glyph_metrics(size, &location);
    let plain = font.glyph_metrics(size, &held);
    let text = window.text_system();
    let gpui = |id: FontId, c: char| {
        text.advance(id, px(instance.size), c)
            .ok()
            .map(|s| f32::from(s.width))
    };
    let mut compared = 0_usize;
    for &(c, glyph) in expected.iter().filter(|(c, _)| c.is_ascii_alphanumeric()) {
        let glyph = SkrifaGlyphId::new(glyph);
        let (Some(want), Some(base), Some(got), Some(got_base)) = (
            asked.advance_width(glyph),
            plain.advance_width(glyph),
            gpui(id, c),
            gpui(default, c),
        ) else {
            return false;
        };
        if base <= 0.0 || got_base <= 0.0 {
            continue;
        }
        let expected_ratio = want / base;
        // Half the expected change, and at least half a percent for rounding in either reader:
        // a face that did not change at all misses by the whole change.
        let slack = ((expected_ratio - 1.0).abs() / 2.0).max(0.005);
        if (got / got_base - expected_ratio).abs() > slack {
            return false;
        }
        compared += 1;
    }
    compared >= MIN_PROBES
}

/// GPUI skips faces without an `m` glyph when it loads a family (Geeza Pro, Apple Color Emoji),
/// but its font fallback still draws characters with them. Shapes each probe character and
/// returns the fallback face that drew at least [`MIN_PROBES`] of them, every one with the
/// expected glyph.
fn by_fallback(window: &Window, font: &Font, expected: &[(char, u32)]) -> Option<FontId> {
    let mut drawn: Vec<(FontId, bool)> = Vec::new();
    for &(c, glyph) in expected {
        let text = c.to_string();
        let line =
            window
                .text_system()
                .layout_line(text.as_str(), px(16.0), &[run(font, &text)], None);
        for shaped in &line.runs {
            let matches = shaped.glyphs.iter().all(|g| g.id.0 == glyph);
            drawn.push((shaped.font_id, matches));
        }
    }
    let mut ids: Vec<FontId> = drawn.iter().map(|(id, _)| *id).collect();
    ids.sort_by_key(|id| id.0);
    ids.dedup();
    ids.into_iter().find(|id| {
        let uses: Vec<bool> = drawn
            .iter()
            .filter(|(d, _)| d == id)
            .map(|(_, m)| *m)
            .collect();
        uses.len() >= MIN_PROBES && uses.iter().all(|m| *m)
    })
}

fn run(font: &Font, text: &str) -> TextRun {
    TextRun {
        len: text.len(),
        font: font.clone(),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// The probe characters the face maps, with their glyph ids. `None` when the face does not parse
/// or maps too few of them to be checked.
fn expected_glyphs(face: &FontData) -> Option<Vec<(char, u32)>> {
    let font = FontRef::from_index(face.bytes(), face.face_index).ok()?;
    let cmap = font.cmap().ok()?;
    let mapped: Vec<(char, u32)> = PROBES
        .chars()
        .filter_map(|c| Some((c, cmap.map_codepoint(c)?.to_u32())))
        .filter(|(_, glyph)| *glyph != 0)
        .collect();
    (mapped.len() >= MIN_PROBES).then_some(mapped)
}

/// True when GPUI shapes every probe character, alone, to the expected glyph in face `id`.
fn same_glyphs(window: &Window, font: &Font, id: FontId, expected: &[(char, u32)]) -> bool {
    expected.iter().all(|&(c, glyph)| {
        let text = c.to_string();
        let line =
            window
                .text_system()
                .layout_line(text.as_str(), px(16.0), &[run(font, &text)], None);
        line.runs
            .iter()
            .filter(|shaped| shaped.font_id == id)
            .flat_map(|shaped| &shaped.glyphs)
            .any(|shaped| shaped.id.0 == glyph)
    })
}

/// The lookups to try: the requested weight (or else the face's own) in the face's own style
/// first, then the rest of the family.
fn candidates(family: &str, face: &FontData, weight: Option<u16>) -> Vec<Font> {
    let own_style = match face.style {
        FontStyle::Normal => GpuiFontStyle::Normal,
        FontStyle::Italic => GpuiFontStyle::Italic,
        FontStyle::Oblique { degrees: _ } => GpuiFontStyle::Oblique,
    };
    let weights = std::iter::once(weight.unwrap_or(face.weight)).chain((1..=9).map(|w| w * 100));
    let styles = [
        own_style,
        GpuiFontStyle::Normal,
        GpuiFontStyle::Italic,
        GpuiFontStyle::Oblique,
    ];
    let mut fonts: Vec<Font> = Vec::new();
    for style in styles {
        for weight in weights.clone() {
            let font = Font {
                family: SharedString::from(family.to_owned()),
                features: FontFeatures::default(),
                fallbacks: None,
                weight: FontWeight(f32::from(weight)),
                style,
            };
            if !fonts.contains(&font) {
                fonts.push(font);
            }
        }
    }
    fonts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::font::FontMetadata;

    #[test]
    fn the_face_own_weight_and_style_come_first() {
        let metadata = FontMetadata {
            family_name: Some("Example".to_owned()),
            weight: 700,
            style: FontStyle::Italic,
            ..FontMetadata::default()
        };
        let Ok(face) = FontData::with_metadata(vec![1_u8].into(), 0, metadata) else {
            panic!("non-empty");
        };
        let list = candidates("Example", &face, None);
        let bold = candidates("Example", &face, Some(800));
        assert_eq!(
            bold.first().map(|f| f.weight),
            Some(FontWeight(800.0)),
            "a requested weight is tried first"
        );
        let first = list.first().map(|f| (f.weight, f.style));
        assert_eq!(first, Some((FontWeight(700.0), GpuiFontStyle::Italic)));
        assert_eq!(
            list.len(),
            9 * 3,
            "nine weights in three styles, no repeats"
        );
    }

    #[test]
    fn a_face_that_does_not_parse_cannot_be_checked() {
        let Ok(face) = FontData::new(vec![1_u8, 2, 3].into(), 0) else {
            panic!("non-empty");
        };
        assert!(expected_glyphs(&face).is_none());
    }
}
