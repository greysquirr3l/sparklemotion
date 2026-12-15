//! Display-list fixtures: a serialised [`DisplayList`] and the files it names.
//!
//! Like the wrench scenes of `WebRender`, these exercise the paint backend with no HTML, CSS or layout
//! in front of it, so a failure here is a paint regression and not an engine one. The fonts and
//! images a list uses are files under the fixtures directory, named by path, so a scene stays
//! readable and small:
//!
//! ```json
//! {
//!   "width": 200, "height": 100, "fuzzy": "0-2;0-40",
//!   "resources": [{ "kind": "image", "id": 0, "path": "images/dot.png" }],
//!   "list": { ... }
//! }
//! ```

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use sparklemotion::domain::display_list::DisplayList;
use sparklemotion::domain::font::FontMetadata;
use sparklemotion::domain::ids::ResourceId;
use sparklemotion::domain::resources::{FontData, ImageData, ImageFormat, Resource, ResourceTable};

use crate::compare::Tolerance;

/// A file the list refers to by resource id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ResourceFile {
    /// A font file.
    Font {
        /// The id the list uses.
        id: u64,
        /// The file, relative to the fixtures directory.
        path: String,
        /// The face inside a collection.
        #[serde(default)]
        face_index: u32,
        /// The family to register the face under.
        #[serde(default)]
        family: Option<String>,
    },
    /// A PNG image.
    Image {
        /// The id the list uses.
        id: u64,
        /// The file, relative to the fixtures directory.
        path: String,
    },
}

/// One display-list fixture.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaintScene {
    /// Viewport width in CSS pixels.
    pub width: u32,
    /// Viewport height in CSS pixels.
    pub height: u32,
    /// WPT fuzzy syntax; exact when absent.
    #[serde(default)]
    pub fuzzy: Option<String>,
    /// The files the list names, in id order.
    #[serde(default)]
    pub resources: Vec<ResourceFile>,
    /// What to paint.
    pub list: DisplayList,
}

impl PaintScene {
    /// Reads a scene from a JSON file.
    ///
    /// # Errors
    ///
    /// Returns an error for an unreadable file or JSON that is not a scene.
    pub fn read(path: &Path) -> Result<Self> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
    }

    /// The scene's tolerance.
    ///
    /// # Errors
    ///
    /// Returns an error for an unreadable `fuzzy` value.
    pub fn tolerance(&self) -> Result<Tolerance> {
        self.fuzzy.as_deref().map_or(Ok(Tolerance::EXACT), |f| {
            Tolerance::parse(f).with_context(|| format!("unreadable fuzzy {f:?}"))
        })
    }

    /// Loads the files the scene names from below `root`, in id order.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing or invalid file, a path that leaves `root`, or ids that are
    /// not 0, 1, 2 and so on in order, which is how [`ResourceTable`] numbers them.
    pub fn resources(&self, root: &Path) -> Result<ResourceTable> {
        let mut table = ResourceTable::new();
        for file in &self.resources {
            let (id, resource) = match file {
                ResourceFile::Font {
                    id,
                    path,
                    face_index,
                    family,
                } => {
                    let metadata = FontMetadata {
                        family_name: family.clone(),
                        ..FontMetadata::default()
                    };
                    let bytes = read_inside(root, path)?;
                    let font = FontData::with_metadata(bytes, *face_index, metadata)
                        .with_context(|| format!("font {path}"))?;
                    (*id, Resource::Font(font))
                }
                ResourceFile::Image { id, path } => {
                    let bytes = read_inside(root, path)?;
                    let image = ImageData::encoded(ImageFormat::Png, bytes)
                        .with_context(|| format!("image {path}"))?;
                    (*id, Resource::Image(image))
                }
            };
            let given = table.insert(resource);
            if given != ResourceId(id) {
                bail!("resource ids must count up from 0 in order; {id} came in as {given:?}");
            }
        }
        Ok(table)
    }
}

/// Reads `relative` below `root`, refusing a path that leaves it.
fn read_inside(root: &Path, relative: &str) -> Result<Arc<[u8]>> {
    let path: PathBuf = root.join(relative);
    let canonical =
        std::fs::canonicalize(&path).with_context(|| format!("resolving {}", path.display()))?;
    let root = std::fs::canonicalize(root)?;
    if !canonical.starts_with(&root) {
        bail!("{relative} is outside the fixtures directory");
    }
    Ok(std::fs::read(&canonical)
        .with_context(|| format!("reading {}", canonical.display()))?
        .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_files_load_in_id_order_and_stay_inside_the_root() {
        let dir = std::env::temp_dir().join(format!("sparklemotion-paint-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 255, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("encodes");
        std::fs::write(dir.join("dot.png"), &png).expect("writes");
        let scene = |resources| PaintScene {
            width: 1,
            height: 1,
            fuzzy: None,
            resources,
            list: DisplayList::new(Vec::new()).expect("empty list"),
        };
        let image = |id: u64, path: &str| ResourceFile::Image {
            id,
            path: path.to_owned(),
        };
        let table = scene(vec![image(0, "dot.png")])
            .resources(&dir)
            .expect("loads");
        assert!(table.image(ResourceId(0)).is_some());
        assert!(scene(vec![image(1, "dot.png")]).resources(&dir).is_err());
        assert!(scene(vec![image(0, "../dot.png")]).resources(&dir).is_err());
        std::fs::remove_dir_all(&dir).expect("cleans up");
    }
}
