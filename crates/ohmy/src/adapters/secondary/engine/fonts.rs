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
//!   Windows fonts' metrics. Parley reads the font's own metrics, so those families are
//!   registered again from copies of their files with a taller `hhea` ascender. A font file
//!   cannot round per size as Chrome does, so each family's extra height is the value that
//!   matches Chrome exactly at 16px and at most sizes from 9px to 48px, and is 1px short at the
//!   others (see [`TALLER`]).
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
    Blob, Collection, CollectionOptions, GenericFamily, SourceCache, SourceKind,
};
use read_fonts::types::Tag;
use read_fonts::{FileRef, FontRef, TableProvider as _};

/// The families Chrome on macOS sets taller than their fonts say, and how much higher their
/// ascender is raised, in ems. Chrome adds `round(0.15 * (ascent + descent))` pixels to the
/// rounded ascent; these are the constants, found by comparing both for every size from 9px to
/// 48px, that match it exactly at 16px and at the most sizes otherwise.
const TALLER: [(&str, f32); 3] = [("Helvetica", 0.1355), ("Times", 0.148), ("Courier", 0.144)];

/// The system font files registered again with every document: the families that need a fixed
/// order, each family's files best first, and on macOS the [`TALLER`] families' files, raised.
/// Read once per process.
static SYSTEM: LazyLock<Vec<Blob<u8>>> = LazyLock::new(|| {
    let mut collection = Collection::new(CollectionOptions {
        shared: false,
        system_fonts: true,
    });
    let mut faces = system_faces(&mut collection);
    let mut blobs = Vec::new();
    if cfg!(target_os = "macos") {
        for bytes in taller(&faces, &|path| std::fs::read(path).ok()) {
            blobs.push(Blob::new(Arc::new(bytes)));
        }
        // Their raised copies are already in a fixed order.
        faces.retain(|face| TALLER.iter().all(|(family, _)| face.family != *family));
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
/// ohmy::adapters::secondary::engine::register_font(bytes);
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
