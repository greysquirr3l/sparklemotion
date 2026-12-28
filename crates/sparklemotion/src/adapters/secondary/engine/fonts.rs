//! The font context each document is built with, with a deterministic face order.
//!
//! fontique 0.12 (Parley's font collection, still the same in 0.13) collects the system's font
//! files into a `HashSet<PathBuf>` on macOS, so a family whose faces come from several files
//! lists them in a different order every time a collection is built. Font matching keeps every
//! face that ties on width, style and weight, and Parley shapes with the first of those that
//! covers the text, so a tie across files is decided at random. Measured on macOS:
//! `font-family: Hoefler Text` came out as Hoefler Text in one run and Hoefler Text Ornaments
//! (same family, weight and style; ornament glyphs) in the next.
//!
//! Fonts registered with a collection take precedence over the system family of the same name.
//! So once per process the system families are scanned for ties across files, and every
//! document's collection registers those families' files again in a fixed order: the file whose
//! face has the most glyphs first (a text face before its ornaments or symbol companion), then
//! by path. Families whose tied files hold identical bytes (two installed copies of one font) are
//! left alone, because either copy draws the same glyphs. A family is also left alone when one
//! of its files holds faces of another family, because registering that file would create a
//! partial copy of the other family that hides the rest of it.
//!
//! Ties inside one collection file (`.ttc`) are already deterministic: the file's faces are
//! always read in index order.
//!
//! On macOS the context also does two things Chrome does there, so `line-height: normal` and
//! generic families lay out as in Chrome:
//!
//! - Chrome (as Safari does) makes Times, Helvetica and Courier taller than their fonts say: it
//!   adds 15% of the rounded ascent and descent, rounded again, to the ascent, to match the
//!   Windows fonts' metrics. The rule is per size, because Chrome rounds the ascent and the
//!   descent before it computes the extra, while a font file's metrics scale linearly with the
//!   size. With the `chrome-font-metrics` feature the patched Parley engine applies the rule
//!   where the metrics of a font are computed for a size, so it holds at every size. Without
//!   that feature the families are registered again from copies of their files with a taller
//!   `hhea` ascender, and each family's extra height is the value that matches Chrome exactly
//!   at 16px and at most sizes from 9px to 48px, and is 1px short at the others (see
//!   [`TALLER`]).
//! - Chrome's `monospace` is Menlo; fontique's is Courier.
//!
//! Windows and Linux need none of this. fontique's `DirectWrite` backend defaults the generics to
//! the families Chrome on Windows uses (Times New Roman, Arial, Consolas, Segoe UI), and its
//! fontconfig backend asks the same service Chrome on Linux asks. The Helvetica, Times and
//! Courier height quirk is Apple's, so it stays macOS-only.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

use parley::FontContext;
use parley::fontique::{
    Attributes, Blob, Collection, CollectionOptions, GenericFamily, QueryFamily, QueryStatus,
    SourceCache, SourceKind,
};
use read_fonts::types::Tag;
use read_fonts::{FileRef, FontRef, TableProvider as _};
use skrifa::MetadataProvider as _;
use skrifa::instance::{LocationRef, Size};
use skrifa::metrics::Metrics;
use style::properties::style_structs::Font as FontStyles;
use style::values::computed::font::{
    FontStyle as StyloFontStyle, GenericFontFamily, SingleFontFamily,
};

/// The families Chrome on macOS sets taller than their fonts say, and how much higher their
/// ascender is raised, in ems. Chrome adds `round(0.15 * (ascent + descent))` pixels to the
/// rounded ascent; these are the constants, found by comparing both for every size from 9px to
/// 48px, that match it exactly at 16px and at the most sizes otherwise.
///
/// The patched Parley engine applies Chrome's rule itself, at every size, so these are only
/// used when the patch is not there.
#[cfg_attr(feature = "chrome-font-metrics", allow(dead_code))]
const TALLER: [(&str, f32); 3] = [("Helvetica", 0.1355), ("Times", 0.148), ("Courier", 0.144)];

/// The system font files registered again with every document: the families that need a fixed
/// order, each family's files best first, and on macOS the [`TALLER`] families' files, raised.
/// Read once per process.
static SYSTEM: LazyLock<Vec<Blob<u8>>> = LazyLock::new(|| {
    let mut collection = Collection::new(CollectionOptions {
        shared: false,
        system_fonts: true,
    });
    // The raised copies are only registered without the patched metrics, so the faces are
    // only sorted then.
    #[cfg_attr(feature = "chrome-font-metrics", allow(unused_mut))]
    let mut faces = system_faces(&mut collection);
    let mut blobs = Vec::new();
    if cfg!(target_os = "macos") {
        // The patched Parley engine raises the ascent the way Chrome does, at every size, so
        // the fonts are used as they are. Without the patch they are registered again from
        // copies of their files with a taller ascender.
        #[cfg(feature = "chrome-font-metrics")]
        parley_engine::chrome_ascent::set_enabled(true);
        #[cfg(not(feature = "chrome-font-metrics"))]
        {
            for bytes in taller(&faces, &|path| std::fs::read(path).ok()) {
                blobs.push(Blob::new(Arc::new(bytes)));
            }
            // Their raised copies are already in a fixed order.
            faces.retain(|face| TALLER.iter().all(|(family, _)| face.family != *family));
        }
    }
    for files in reorder(&faces, &|path| std::fs::read(path).ok()) {
        for (_, bytes) in files {
            blobs.push(Blob::new(Arc::new(bytes)));
        }
    }
    blobs
});

/// Font files the application bundles, registered with every document made after them.
static BUNDLED: RwLock<Vec<Blob<u8>>> = RwLock::new(Vec::new());

/// Adds a font file (TTF, OTF, TTC, WOFF or WOFF2 bytes) to every document made from now on. A
/// bundled family takes precedence over a system family of the same name.
///
/// ```
/// // The bytes of a font the application ships, for example from `include_bytes!`.
/// let bytes: Vec<u8> = Vec::new();
/// sparklemotion::adapters::secondary::engine::register_font(bytes);
/// ```
pub fn register_font(bytes: Vec<u8>) {
    BUNDLED
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .push(Blob::new(Arc::new(bytes)));
}

/// A font context like the one Blitz builds by default (system fonts and Blitz's list-bullet
/// font), with the families that tie across files registered in a fixed order.
///
/// The collection is shared: a clone sees the fonts registered with any other clone later. The
/// placeholder layouts keep a clone of the document's, so they find each `@font-face` font
/// under the family the rule names, after Blitz has decoded WOFF and WOFF2.
pub(super) fn font_context() -> FontContext {
    let mut collection = Collection::new(CollectionOptions {
        shared: true,
        system_fonts: true,
    });
    collection.register_fonts(Blob::new(Arc::new(blitz_dom::BULLET_FONT)), None);
    for blob in SYSTEM.iter() {
        collection.register_fonts(blob.clone(), None);
    }
    for blob in BUNDLED
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
    {
        collection.register_fonts(blob.clone(), None);
    }
    if cfg!(target_os = "macos") {
        chrome_generics(&mut collection);
    }
    FontContext {
        source_cache: SourceCache::new_shared(),
        collection,
    }
}

/// The height of one of the font's lines: what `line-height: normal` means.
///
/// The cascade cannot work this out: Stylo's servo build has no font metrics, so `normal`
/// computes to nothing and the `lh` unit has nothing to resolve against. Parley works it out
/// the same way this does — the ascent, the descent and the leading of the face, each rounded
/// to whole pixels, added up — so the box the engine gives a text control is as tall as the
/// line its text is drawn in, and the text sits in it as it does in Chrome.
///
/// `None` when the font is not there: a family no font answers to has no line height, and the
/// control keeps the height the cascade gave it.
pub(super) fn normal_line_height(ctx: &mut FontContext, font: &FontStyles) -> Option<f32> {
    let metrics = line_metrics(ctx, font)?;
    let height = metrics.ascent + metrics.descent + metrics.leading;
    height.is_finite().then_some(height)
}

/// The metrics of the font a style asks for, each rounded to whole pixels: the ascent above
/// the baseline, the descent below it, and the leading between the lines.
///
/// The rounding is what `line-height: normal` does, and what Parley does, so that a line is a
/// whole number of pixels tall.
pub(super) struct LineMetrics {
    /// The distance from the baseline to the top of the font, in pixels.
    pub(super) ascent: f32,
    /// The distance from the baseline to the bottom of the font, in pixels.
    pub(super) descent: f32,
    /// The space the font asks for between its lines, in pixels.
    pub(super) leading: f32,
}

/// The face a style asks for: the file it is in, the face's index in that file, the
/// variations to read it at, and the size to read it at.
struct StyledFace {
    /// The file the face is in.
    blob: Blob<u8>,
    /// The face's index in the file.
    index: u32,
    /// The variations to read the face at.
    location: skrifa::instance::Location,
    /// The size to read the face at.
    size: f32,
}

impl StyledFace {
    /// The face itself, or `None` when the file cannot be read as a font.
    fn font(&self) -> Option<skrifa::FontRef<'_>> {
        skrifa::FontRef::from_index(self.blob.as_ref(), self.index).ok()
    }

    /// The face's glyph metrics at its size, or `None` when the file cannot be read as a
    /// font.
    fn glyph_metrics(&self) -> Option<skrifa::metrics::GlyphMetrics<'_>> {
        let font = self.font()?;
        Some(skrifa::metrics::GlyphMetrics::new(
            &font,
            Size::new(self.size),
            LocationRef::from(&self.location),
        ))
    }
}

/// The face a style asks for, or `None` when no face of that font is there.
fn face_of(ctx: &mut FontContext, font: &FontStyles) -> Option<StyledFace> {
    let size = font.font_size.computed_size().px();
    if !size.is_finite() || size <= 0.0 {
        return None;
    }
    let mut query = ctx.collection.query(&mut ctx.source_cache);
    query.set_families(font.font_family.families.iter().map(query_family));
    query.set_attributes(Attributes {
        width: parley::fontique::FontWidth::from_percentage(font.font_width.0.to_float()),
        weight: parley::fontique::FontWeight::new(font.font_weight.value()),
        style: font_style(font.font_style),
    });
    let mut found = None;
    query.matches_with(|candidate| {
        found = Some(candidate.clone());
        QueryStatus::Stop
    });
    let candidate = found?;
    let face = skrifa::FontRef::from_index(candidate.blob.as_ref(), candidate.index).ok()?;
    let location = face.axes().location(variations(font));
    Some(StyledFace {
        blob: candidate.blob,
        index: candidate.index,
        location,
        size,
    })
}

/// The metrics of the font a style asks for, or `None` when no face of that font is there.
pub(super) fn line_metrics(ctx: &mut FontContext, font: &FontStyles) -> Option<LineMetrics> {
    let face = face_of(ctx, font)?;
    let font_ref = face.font()?;
    let metrics = Metrics::new(
        &font_ref,
        Size::new(face.size),
        LocationRef::from(&face.location),
    );
    // The descent is negative in the font's own metrics.
    let ascent = metrics.ascent.round();
    let descent = -metrics.descent.round();
    let leading = metrics.leading.round();
    // Chrome raises the ascent of the Times, Helvetica and Courier families on macOS, and the
    // patched Parley engine raises the text's ascent the same way. The line a control is given
    // has to be the line its text is drawn in, so the raise belongs here too. Without the
    // patch the families are registered from copies of their files with a taller ascender, and
    // the ascent the file gives is the raised one already.
    #[cfg(feature = "chrome-font-metrics")]
    let ascent =
        parley_engine::chrome_ascent::raised_ascent_for(&face.blob, face.index, ascent, descent);
    Some(LineMetrics {
        ascent,
        descent,
        leading,
    })
}

/// The widths of the characters of the font a style asks for, as Chrome measures them.
///
/// Chrome gives a text control its default width from the width of a character of its font:
/// the `size` attribute of an input counts characters, and so does the `cols` attribute of
/// a textarea. The width of a character is the font's average character width, which Chrome
/// reads from the font's own tables.
pub(super) struct CharWidths {
    /// The average width of a character, in pixels.
    pub(super) average: f32,
    /// The width of the widest character, in pixels: zero where Chrome does not trust the
    /// font's average, and then takes no notice of the widest character either.
    pub(super) widest: f32,
}

/// The widths of the characters of the font a style asks for, or `None` when no face of that
/// font is there.
///
/// Chrome reads the average character width from the font's OS/2 table, and the width of an
/// `x` where the font has no such table. On macOS it reads the width of the `x` in every
/// case: the average in the table is not the width the font draws there.
pub(super) fn char_widths(ctx: &mut FontContext, font: &FontStyles) -> Option<CharWidths> {
    let face = face_of(ctx, font)?;
    let font_ref = face.font()?;
    let head = font_ref.head().ok()?;
    let upem = f32::from(head.units_per_em());
    if upem <= 0.0 {
        return None;
    }
    let glyphs = face.glyph_metrics()?;
    let charmap = skrifa::charmap::Charmap::new(&font_ref);
    let width_of = |ch: char| {
        charmap
            .map(ch)
            .and_then(|glyph| glyphs.advance_width(glyph))
    };
    // The width of an `x`: the character Chrome measures where the font's own average
    // character width is of no use.
    let x = width_of('x')?;
    // The average the font's own table gives, where the table has one that says something.
    let table = if cfg!(target_os = "macos") {
        None
    } else {
        font_ref.os2().ok().and_then(|os2| {
            let units = f32::from(os2.x_avg_char_width());
            (units > 0.0).then(|| units / upem * face.size)
        })
    };
    let raw = table.unwrap_or(x);
    // Chrome does not trust the average of a font whose zero is much narrower than it: such
    // a table belongs to a font of full-width characters, and Chrome measures the zero
    // instead. A family Chrome knows to be one of those is not measured at all.
    let zero = width_of('0');
    let trusted = !without_average(font) && !zero.is_some_and(|width| raw > width * 1.7);
    let average = if trusted {
        // Chrome rounds the average up to the next whole pixel when its fraction is half or
        // more, and keeps it as it is otherwise.
        raw.max(raw.round())
    } else {
        zero.unwrap_or(raw)
    };
    let widest = if !trusted {
        // Where the average is not trusted, Chrome takes no notice of the widest character.
        0.0
    } else if cfg!(target_os = "macos") {
        // Chrome on macOS takes the font's ascent as the width of the widest character.
        let metrics = Metrics::new(
            &font_ref,
            Size::new(face.size),
            LocationRef::from(&face.location),
        );
        raw.max(metrics.ascent)
    } else {
        // The width of the font's own bounding box, in whole pixels.
        let units = f32::from(head.x_max()) - f32::from(head.x_min());
        (units / upem * face.size).round()
    };
    Some(CharWidths { average, widest })
}

/// The families whose average character width Chrome does not trust: the fonts whose
/// characters are full width, so that the average in their tables is the width of a
/// full-width character rather than the average of the font. Chrome measures the width of
/// a zero in these, and so does the engine.
const FAMILIES_WITHOUT_AVERAGE: [&str; 34] = [
    "American Typewriter",
    "Arial Hebrew",
    "Chalkboard",
    "Cochin",
    "Corsiva Hebrew",
    "Courier",
    "Euphemia UCAS",
    "Geneva",
    "Gill Sans",
    "Hei",
    "Helvetica",
    "Hoefler Text",
    "InaiMathi",
    "Kai",
    "Lucida Grande",
    "Marker Felt",
    "Monaco",
    "Mshtakan",
    "New Peninim MT",
    "Osaka",
    "Raanana",
    "STHeiti",
    "Symbol",
    "Times",
    "Apple Braille",
    "Apple LiGothic",
    "Apple LiSung",
    "Apple Symbols",
    "AppleGothic",
    "AppleMyungjo",
    "#GungSeo",
    "#HeadLineA",
    "#PCMyungjo",
    "#PilGi",
];

/// Whether the family a style asks for is one whose average character width Chrome does not
/// trust.
fn without_average(font: &FontStyles) -> bool {
    let Some(SingleFontFamily::FamilyName(name)) = font.font_family.families.list.first() else {
        return false;
    };
    FAMILIES_WITHOUT_AVERAGE.contains(&name.name.as_str())
}

/// The fontique family a CSS family name or generic keyword asks for.
fn query_family(family: &SingleFontFamily) -> QueryFamily<'_> {
    match family {
        SingleFontFamily::FamilyName(name) => QueryFamily::Named(&name.name),
        SingleFontFamily::Generic(generic) => QueryFamily::Generic(generic_family(*generic)),
    }
}

/// The fontique family a CSS generic keyword asks for.
const fn generic_family(generic: GenericFontFamily) -> GenericFamily {
    match generic {
        GenericFontFamily::None | GenericFontFamily::SansSerif => GenericFamily::SansSerif,
        GenericFontFamily::Serif => GenericFamily::Serif,
        GenericFontFamily::Monospace => GenericFamily::Monospace,
        GenericFontFamily::Cursive => GenericFamily::Cursive,
        GenericFontFamily::Fantasy => GenericFamily::Fantasy,
        GenericFontFamily::SystemUi => GenericFamily::SystemUi,
    }
}

/// The fontique slant a CSS font style asks for.
fn font_style(style: StyloFontStyle) -> parley::fontique::FontStyle {
    match style {
        StyloFontStyle::NORMAL => parley::fontique::FontStyle::Normal,
        StyloFontStyle::ITALIC => parley::fontique::FontStyle::Italic,
        style => parley::fontique::FontStyle::Oblique(Some(style.oblique_degrees())),
    }
}

/// The variation settings of a font, as the tags and values its metrics are read at.
fn variations(font: &FontStyles) -> Vec<(Tag, f32)> {
    font.font_variation_settings
        .0
        .iter()
        .map(|setting| (Tag::new(&setting.tag.0.to_be_bytes()), setting.value))
        .collect()
}

/// One system face: its family, where it lives, and the attributes matching compares.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Face {
    family: String,
    path: PathBuf,
    index: u32,
    /// Width, style and weight, as matching compares them.
    attributes: String,
}

fn system_faces(collection: &mut Collection) -> Vec<Face> {
    let names: Vec<String> = collection.family_names().map(str::to_owned).collect();
    let mut faces = Vec::new();
    for name in names {
        let Some(family) = collection.family_by_name(&name) else {
            continue;
        };
        for font in family.fonts() {
            if let SourceKind::Path(path) = &font.source().kind {
                faces.push(Face {
                    family: family.name().to_owned(),
                    path: path.to_path_buf(),
                    index: font.index(),
                    attributes: format!(
                        "{:?}/{:?}/{:?}",
                        font.width(),
                        font.style(),
                        font.weight()
                    ),
                });
            }
        }
    }
    faces
}

/// For each family that needs it, its files in registration order with their bytes.
fn reorder(
    faces: &[Face],
    read: &dyn Fn(&Path) -> Option<Vec<u8>>,
) -> Vec<Vec<(PathBuf, Vec<u8>)>> {
    let mut owners: BTreeMap<&Path, BTreeSet<&str>> = BTreeMap::new();
    let mut families: BTreeMap<&str, Vec<&Face>> = BTreeMap::new();
    for face in faces {
        owners.entry(&face.path).or_default().insert(&face.family);
        families.entry(&face.family).or_default().push(face);
    }
    let mut out = Vec::new();
    for members in families.values() {
        let mut ties: BTreeMap<&str, BTreeSet<&Path>> = BTreeMap::new();
        for face in members {
            ties.entry(&face.attributes).or_default().insert(&face.path);
        }
        let tie_groups: Vec<&BTreeSet<&Path>> =
            ties.values().filter(|files| files.len() > 1).collect();
        if tie_groups.is_empty() {
            continue;
        }
        let files: BTreeSet<&Path> = members.iter().map(|face| face.path.as_path()).collect();
        if files
            .iter()
            .any(|path| owners.get(path).is_some_and(|o| o.len() > 1))
        {
            continue;
        }
        let Some(bytes) = files
            .iter()
            .map(|path| Some((path.to_path_buf(), read(path)?)))
            .collect::<Option<BTreeMap<PathBuf, Vec<u8>>>>()
        else {
            continue;
        };
        let identical = tie_groups.iter().all(|group| {
            let mut contents = group.iter().filter_map(|path| bytes.get(*path));
            contents
                .next()
                .is_none_or(|first| contents.all(|other| other == first))
        });
        if identical {
            continue;
        }
        let glyphs = |path: &Path| {
            members
                .iter()
                .filter(|face| face.path == path)
                .filter_map(|face| {
                    let data = bytes.get(path)?;
                    let font = FontRef::from_index(data, face.index).ok()?;
                    Some(font.maxp().ok()?.num_glyphs())
                })
                .max()
                .unwrap_or(0)
        };
        let ranks: BTreeMap<PathBuf, u16> = bytes.keys().map(|p| (p.clone(), glyphs(p))).collect();
        let mut order: Vec<(PathBuf, Vec<u8>)> = bytes.into_iter().collect();
        order.sort_by_key(|(path, _)| {
            (Reverse(ranks.get(path).copied().unwrap_or(0)), path.clone())
        });
        out.push(order);
    }
    out
}

/// Points the generic families at the families Chrome on macOS uses: `monospace` at Menlo
/// first, and each generic at the registered family of a name (a raised [`TALLER`] copy) rather
/// than the system one, since the generic lists hold the system families' ids.
fn chrome_generics(collection: &mut Collection) {
    let generics = [
        GenericFamily::Serif,
        GenericFamily::SansSerif,
        GenericFamily::Monospace,
        GenericFamily::Cursive,
        GenericFamily::Fantasy,
        GenericFamily::SystemUi,
        GenericFamily::UiSerif,
        GenericFamily::UiSansSerif,
        GenericFamily::UiMonospace,
    ];
    for generic in generics {
        // The ids are copied out first: naming them borrows the collection again.
        let mut ids = Vec::new();
        ids.extend(collection.generic_families(generic));
        let mut names: Vec<String> = ids
            .into_iter()
            .filter_map(|id| collection.family_name(id).map(str::to_owned))
            .collect();
        if generic == GenericFamily::Monospace {
            names.retain(|name| name != "Menlo");
            names.insert(0, "Menlo".to_owned());
        }
        let resolved: Vec<_> = names
            .iter()
            .filter_map(|name| collection.family_id(name))
            .collect();
        if !resolved.is_empty() {
            collection.set_generic_families(generic, resolved.into_iter());
        }
    }
}

/// The files of the [`TALLER`] families, read with `read` and raised. A file that also holds
/// another family's faces is left alone: registering it would make a partial copy of that
/// family that hides the rest of it.
#[cfg_attr(feature = "chrome-font-metrics", allow(dead_code))]
fn taller(faces: &[Face], read: &dyn Fn(&Path) -> Option<Vec<u8>>) -> Vec<Vec<u8>> {
    let mut owners: BTreeMap<&Path, BTreeSet<&str>> = BTreeMap::new();
    for face in faces {
        owners.entry(&face.path).or_default().insert(&face.family);
    }
    let mut out = Vec::new();
    for (family, extra) in TALLER {
        let files: BTreeSet<&Path> = faces
            .iter()
            .filter(|face| face.family == family)
            .map(|face| face.path.as_path())
            .collect();
        for path in files {
            if owners.get(path).is_some_and(|o| o.len() > 1) {
                continue;
            }
            let Some(mut bytes) = read(path) else {
                continue;
            };
            if raise_ascender(&mut bytes, extra) {
                out.push(bytes);
            }
        }
    }
    out
}

/// Raises the `hhea` ascender of every face in `bytes` (a font file or collection) by `extra`
/// ems. False when the file cannot be read as a font or a face has no `head` or `hhea`.
#[cfg_attr(feature = "chrome-font-metrics", allow(dead_code))]
fn raise_ascender(bytes: &mut [u8], extra: f32) -> bool {
    let hhea = Tag::new(b"hhea");
    let mut edits: Vec<(usize, i16)> = Vec::new();
    {
        let Ok(file) = FileRef::new(bytes) else {
            return false;
        };
        for font in file.fonts() {
            let Ok(font) = font else {
                return false;
            };
            let (Ok(head), Ok(table)) = (font.head(), font.hhea()) else {
                return false;
            };
            let Some(record) = font
                .table_directory
                .table_records()
                .iter()
                .find(|r| r.tag() == hhea)
            else {
                return false;
            };
            // The ascender follows the table's 4-byte version.
            let Ok(at) = usize::try_from(record.offset()).map(|o| o.saturating_add(4)) else {
                return false;
            };
            let units = (extra * f32::from(head.units_per_em())).round();
            let raised = f32::from(table.ascender().to_i16()) + units;
            #[expect(
                clippy::cast_possible_truncation,
                reason = "clamped to the i16 range first"
            )]
            let raised = raised.clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
            if !edits.iter().any(|(offset, _)| *offset == at) {
                edits.push((at, raised));
            }
        }
    }
    for (at, value) in edits {
        let Some(slot) = bytes.get_mut(at..at.saturating_add(2)) else {
            return false;
        };
        slot.copy_from_slice(&value.to_be_bytes());
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Chrome's rule: the extra ascent is 15% of the rounded ascent and descent, rounded
    /// again, and it is added to the ascent.
    #[cfg(feature = "chrome-font-metrics")]
    #[test]
    fn the_extra_ascent_is_fifteen_percent_of_the_rounded_height() {
        use parley_engine::chrome_ascent;
        assert_eq!(chrome_ascent::extra_ascent(12.0, 4.0), 2.0);
        assert_eq!(chrome_ascent::extra_ascent(13.0, 4.0), 3.0);
        assert_eq!(chrome_ascent::extra_ascent(0.0, 0.0), 0.0);
        assert!(chrome_ascent::family_is_taller("Helvetica"));
        assert!(chrome_ascent::family_is_taller("Times"));
        assert!(chrome_ascent::family_is_taller("Courier"));
        assert!(!chrome_ascent::family_is_taller("Arial"));
    }

    /// Chrome's rule, applied: the ascent the text is laid out with is the font's own ascent,
    /// rounded to whole pixels, raised by the extra.
    #[cfg(feature = "chrome-font-metrics")]
    #[test]
    fn the_ascent_is_the_rounded_one_raised_by_the_extra() {
        use parley_engine::chrome_ascent;
        // Times at 16px: the font's ascent is 12 and its descent 4, so the extra is 2.
        assert_eq!(chrome_ascent::raised_ascent(12.0, 4.0), 14.0);
        // Times at 30px: the font's ascent is 22.5 and its descent 7.5, so the extra is 5.
        assert_eq!(chrome_ascent::raised_ascent(22.5, 7.5), 28.0);
        // The descent is the distance below the baseline, so it counts as it is.
        assert_eq!(chrome_ascent::raised_ascent(12.0, -4.0), 14.0);
        assert_eq!(chrome_ascent::raised_ascent(0.0, 0.0), 0.0);
    }

    /// Chrome's rule, applied to a face: the ascent of a family Chrome does not make taller
    /// is the font's own.
    #[cfg(feature = "chrome-font-metrics")]
    #[test]
    fn a_face_of_another_family_keeps_its_ascent() {
        use parley_engine::chrome_ascent;
        let bytes = Blob::new(Arc::new(blitz_dom::BULLET_FONT.to_vec()));
        assert_eq!(chrome_ascent::raised_ascent_for(&bytes, 0, 12.0, 4.0), 12.0);
    }

    /// Chrome's rule, applied to a face of one of the families it makes taller: the ascent of
    /// the face is raised, the way the ascent of the text drawn with it is.
    #[cfg(all(feature = "chrome-font-metrics", target_os = "macos"))]
    #[test]
    fn a_face_of_a_taller_family_is_raised() {
        use parley_engine::chrome_ascent;
        // The font context turns the rule on, as it does on macOS.
        drop(font_context());
        let mut collection = Collection::new(CollectionOptions {
            shared: false,
            system_fonts: true,
        });
        let faces = system_faces(&mut collection);
        let face = faces
            .iter()
            .find(|face| face.family == "Helvetica")
            .expect("macOS has Helvetica");
        let bytes = Blob::new(Arc::new(
            std::fs::read(&face.path).expect("the font file is there"),
        ));
        // Times at 16px: the font's ascent is 12 and its descent 4, so the extra is 2.
        assert_eq!(
            chrome_ascent::raised_ascent_for(&bytes, face.index, 12.0, 4.0),
            14.0
        );
    }

    #[test]
    fn the_ascender_rises_by_the_given_share_of_the_em() {
        let mut bytes = blitz_dom::BULLET_FONT.to_vec();
        let before = FontRef::new(&bytes)
            .and_then(|f| Ok((f.head()?.units_per_em(), f.hhea()?.ascender().to_i16())))
            .expect("the bullet font has head and hhea");
        assert!(raise_ascender(&mut bytes, 0.15));
        let after = FontRef::new(&bytes)
            .and_then(|f| f.hhea())
            .map(|h| h.ascender().to_i16())
            .expect("still a font");
        let expected = (0.15 * f32::from(before.0)).round();
        assert!((f32::from(after - before.1) - expected).abs() < f32::EPSILON);
        assert!(!raise_ascender(&mut [0_u8; 8], 0.15));
    }

    #[test]
    fn a_file_shared_with_another_family_is_not_raised() {
        let faces = [
            face("Helvetica", "/h.ttc", "a"),
            face("Times", "/shared.ttc", "a"),
            face("Other", "/shared.ttc", "b"),
        ];
        let read = |path: &Path| {
            (path == Path::new("/h.ttc") || path == Path::new("/shared.ttc"))
                .then(|| blitz_dom::BULLET_FONT.to_vec())
        };
        assert_eq!(taller(&faces, &read).len(), 1);
    }

    /// Helvetica at 16px: Chrome's line is 18px with the baseline 14px down (12 + 2 of the
    /// extra 15%), where the font alone gives 16 and 12.
    #[cfg(target_os = "macos")]
    #[test]
    fn helvetica_is_as_tall_as_in_chrome_at_16px() {
        let Ok(mut bytes) = std::fs::read("/System/Library/Fonts/Helvetica.ttc") else {
            return;
        };
        assert!(raise_ascender(&mut bytes, 0.1355));
        let font = FileRef::new(&bytes)
            .ok()
            .and_then(|f| f.fonts().next())
            .and_then(Result::ok)
            .expect("Helvetica parses");
        let em = f32::from(font.head().expect("head").units_per_em());
        let hhea = font.hhea().expect("hhea");
        let px = |units: i16| (f32::from(units) / em * 16.0).round();
        assert_eq!(px(hhea.ascender().to_i16()), 14.0);
        assert_eq!(
            px(hhea.ascender().to_i16()) + px(-hhea.descender().to_i16()),
            18.0
        );
    }

    fn face(family: &str, path: &str, attributes: &str) -> Face {
        Face {
            family: family.to_owned(),
            path: PathBuf::from(path),
            index: 0,
            attributes: attributes.to_owned(),
        }
    }

    fn paths(order: &[(PathBuf, Vec<u8>)]) -> Vec<&str> {
        order.iter().filter_map(|(p, _)| p.to_str()).collect()
    }

    #[test]
    fn only_families_with_differing_ties_across_files_are_reordered() {
        let faces = [
            face("Tied", "/a.ttf", "regular"),
            face("Tied", "/b.ttf", "regular"),
            face("Tied", "/c.ttf", "bold"),
            face("Copies", "/x.ttf", "regular"),
            face("Copies", "/y.ttf", "regular"),
            face("Single", "/s.ttf", "regular"),
        ];
        let read = |path: &Path| match path.to_str() {
            Some("/x.ttf" | "/y.ttf") => Some(vec![7]),
            Some(other) => Some(other.as_bytes().to_vec()),
            None => None,
        };
        let out = reorder(&faces, &read);
        assert_eq!(
            out.len(),
            1,
            "identical copies and untied families are left alone"
        );
        let first = out.first().map(|o| paths(o));
        assert_eq!(
            first,
            Some(vec!["/a.ttf", "/b.ttf", "/c.ttf"]),
            "every file of the family"
        );
    }

    #[test]
    fn a_family_sharing_a_file_with_another_family_is_left_alone() {
        let faces = [
            face("A", "/shared.ttc", "regular"),
            face("A", "/other.ttf", "regular"),
            face("B", "/shared.ttc", "bold"),
        ];
        let read = |path: &Path| path.to_str().map(|s| s.as_bytes().to_vec());
        assert_eq!(
            reorder(&faces, &read),
            Vec::<Vec<(PathBuf, Vec<u8>)>>::new()
        );
    }

    /// Hoefler Text Ornaments shares Hoefler Text's family, weight and style in another file.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_text_face_comes_before_its_ornaments_every_time() {
        let text = "/System/Library/Fonts/Supplemental/Hoefler Text.ttc";
        let ornaments = "/System/Library/Fonts/Supplemental/Hoefler Text Ornaments.ttf";
        let first_regular = || {
            let mut context = font_context();
            let family = context
                .collection
                .family_by_name("Hoefler Text")
                .expect("installed");
            family
                .fonts()
                .iter()
                .find(|f| format!("{:?}/{:?}", f.style(), f.weight()) == "Normal/FontWeight(400.0)")
                .and_then(|f| match &f.source().kind {
                    SourceKind::Memory(blob) => Some(blob.len()),
                    SourceKind::Path(_) => None,
                })
        };
        let text_len = std::fs::metadata(text).map(|m| m.len()).expect("text face");
        assert!(std::fs::metadata(ornaments).is_ok(), "ornaments installed");
        for _ in 0..3 {
            let len = first_regular().and_then(|l| u64::try_from(l).ok());
            assert_eq!(len, Some(text_len), "the registered text face comes first");
        }
    }

    /// Chrome on Windows resolves the generic families to these, and fontique's `DirectWrite`
    /// backend defaults to the same, so Windows needs no remapping like macOS does.
    #[cfg(target_os = "windows")]
    #[test]
    fn the_generic_families_are_the_ones_chrome_uses_on_windows() {
        let mut context = font_context();
        for (generic, want) in [
            (GenericFamily::Serif, "Times New Roman"),
            (GenericFamily::SansSerif, "Arial"),
            (GenericFamily::Monospace, "Consolas"),
            (GenericFamily::SystemUi, "Segoe UI"),
        ] {
            // The id is taken first: naming it borrows the collection again.
            let id = context.collection.generic_families(generic).next();
            let first = id.and_then(|id| context.collection.family_name(id).map(str::to_owned));
            assert_eq!(first.as_deref(), Some(want), "{generic:?}");
        }
    }

    /// On Linux fontique asks fontconfig, as Chrome does, so every generic has a family.
    #[cfg(target_os = "linux")]
    #[test]
    fn every_generic_family_resolves_through_fontconfig() {
        let mut context = font_context();
        for generic in [
            GenericFamily::Serif,
            GenericFamily::SansSerif,
            GenericFamily::Monospace,
        ] {
            assert!(
                context
                    .collection
                    .generic_families(generic)
                    .next()
                    .is_some(),
                "{generic:?}"
            );
        }
    }
}
