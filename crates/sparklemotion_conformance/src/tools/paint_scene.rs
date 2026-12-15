//! Turns a text-free HTML page into a display-list fixture.
//!
//! ```text
//! cargo run -p sparklemotion_conformance --bin paint_scene -- fixtures/paint/src/<name>.html
//! ```
//!
//! The engine lays the page out once and builds its display list; the list is written to
//! `fixtures/paint/<name>.json` and each image it uses to `fixtures/paint/images/<name>-<id>.png`,
//! named by path from the JSON. Once written, a fixture no longer depends on the engine: the
//! harness paints the JSON with the paint backend alone. A page with text is refused, because
//! fonts are system files that would differ between machines. Afterwards, bless the reference
//! images with `SPARKLEMOTION_BLESS=1 cargo test -p sparklemotion_conformance --test conformance`.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use sparklemotion::adapters::secondary::engine::{EngineDocument, EngineOptions};
use sparklemotion::domain::geometry::{Px, Scale};
use sparklemotion::domain::resources::{ImageData, ImageFormat, Resource};
use sparklemotion::domain::viewport::{MediaFeatures, Viewport};
use sparklemotion_conformance::fixture::page_size;
use sparklemotion_conformance::fixtures_dir;
use sparklemotion_conformance::paint::{PaintScene, ResourceFile};

/// Writes one image resource as a PNG under the fixtures directory.
fn write_image(image: &ImageData, root: &Path, relative: &str) -> Result<()> {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match image {
        ImageData::Encoded {
            format: ImageFormat::Png,
            bytes,
        } => std::fs::write(&path, bytes)?,
        ImageData::Encoded { bytes, format: _ } => {
            image::load_from_memory(bytes)?.to_rgba8().save(&path)?;
        }
        ImageData::Rgba8 {
            width,
            height,
            pixels,
        } => image::RgbaImage::from_raw(*width, *height, pixels.to_vec())
            .context("pixel buffer does not match its size")?
            .save(&path)?,
    }
    Ok(())
}

fn main() -> Result<()> {
    let Some(source) = std::env::args().nth(1).map(PathBuf::from) else {
        bail!("usage: paint_scene <page.html>");
    };
    let name = source
        .file_stem()
        .context("the page has no file name")?
        .to_string_lossy()
        .into_owned();
    let html = std::fs::read_to_string(&source)
        .with_context(|| format!("reading {}", source.display()))?;
    let (width, height) = page_size(&html)?;
    #[expect(
        clippy::cast_precision_loss,
        reason = "fixture viewports are a few hundred pixels"
    )]
    let viewport = Viewport::new(Px(width as f32), Px(height as f32), Scale::IDENTITY)?;
    let media = MediaFeatures {
        viewport,
        ..MediaFeatures::default()
    };
    let mut doc = EngineDocument::from_html(&html, EngineOptions::default().with_media(media))?;
    doc.resolve(0.0)?;
    let build = doc.build_display_list()?;
    let root = fixtures_dir();
    let mut resources = Vec::new();
    for (id, resource) in build.resources.iter() {
        match resource {
            Resource::Font(_) => bail!("{} draws text; paint fixtures cannot", source.display()),
            Resource::Image(image) => {
                let path = format!("paint/images/{name}-{}.png", id.0);
                write_image(image, &root, &path)?;
                resources.push(ResourceFile::Image { id: id.0, path });
            }
        }
    }
    let scene = PaintScene {
        width,
        height,
        fuzzy: None,
        resources,
        list: build.list,
    };
    let out = root.join("paint").join(format!("{name}.json"));
    std::fs::write(&out, serde_json::to_string_pretty(&scene)? + "\n")
        .with_context(|| format!("writing {}", out.display()))?;
    println!("{}", out.display());
    Ok(())
}
