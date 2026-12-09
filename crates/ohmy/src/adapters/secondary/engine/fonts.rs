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

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

use parley::FontContext;
use parley::fontique::{Blob, Collection, CollectionOptions, SourceCache, SourceKind};
use read_fonts::{FontRef, TableProvider as _};

/// The font files of the families that need a fixed order, each family's files best first, with
/// their bytes. Read once per process.
static REORDERED: LazyLock<Vec<Blob<u8>>> = LazyLock::new(|| {
    let mut collection = Collection::new(CollectionOptions {
        shared: false,
        system_fonts: true,
    });
    let faces = system_faces(&mut collection);
    let mut blobs = Vec::new();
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
    for blob in REORDERED.iter() {
        collection.register_fonts(blob.clone(), None);
    }
    for blob in BUNDLED
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
    {
        collection.register_fonts(blob.clone(), None);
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
