//! Running fixtures: render, compare, and keep the evidence of a failure.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use image::RgbaImage;

use crate::chrome::GHOST_ROWS;
use crate::compare::{Difference, RENDERER_NOISE, compare, compare_above, diff_image_above};
use crate::fixture::{Fixture, Kind};
use crate::paint::PaintScene;
use crate::render::{Renderer, Route};

/// How a fixture came out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Within its tolerance.
    Pass,
    /// Rendered, but outside its tolerance (or, for a mismatch test, not different enough).
    Fail(String),
    /// Could not be rendered or compared at all.
    Error(String),
}

/// The result of one fixture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// The fixture's id.
    pub id: String,
    /// Its area.
    pub area: String,
    /// How it came out.
    pub verdict: Verdict,
    /// For a display list: how the native route compared with the same image, which shows
    /// what degrades without the rasteriser.
    pub native: Option<Verdict>,
}

impl Outcome {
    /// True for a pass.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.verdict == Verdict::Pass
    }
}

/// Where a run writes images, and whether it may rewrite paint references.
#[derive(Debug, Clone, Default)]
pub struct Settings {
    /// The fixtures directory.
    pub root: PathBuf,
    /// Where to write the actual, expected and diff images of a failure; none when `None`.
    pub diffs: Option<PathBuf>,
    /// Rewrite each display list's reference image from the raster route.
    pub bless_paint: bool,
}

/// Renders and compares one fixture.
pub fn run(renderer: &mut Renderer, fixture: &Fixture, settings: &Settings) -> Outcome {
    let (verdict, native) = match judge(renderer, fixture, settings) {
        Ok(found) => found,
        Err(error) => (Verdict::Error(format!("{error:#}")), None),
    };
    Outcome {
        id: fixture.id.clone(),
        area: fixture.area.clone(),
        verdict,
        native,
    }
}

fn judge(
    renderer: &mut Renderer,
    fixture: &Fixture,
    settings: &Settings,
) -> Result<(Verdict, Option<Verdict>)> {
    let root = &settings.root;
    match &fixture.kind {
        Kind::Wpt {
            reference,
            mismatch,
        } => {
            let actual = renderer.html(&fixture.path, root, fixture.size)?;
            let expected = renderer.html(reference, root, fixture.size)?;
            let verdict = verdict(fixture, &actual, &expected, *mismatch, settings)?;
            Ok((verdict, None))
        }
        Kind::Chrome { png } => {
            let expected = read_png(png).context("no Chrome reference; run chrome_refs")?;
            let actual = renderer.html(&fixture.path, root, fixture.size)?;
            Ok((verdict(fixture, &actual, &expected, false, settings)?, None))
        }
        Kind::Recipe { png, state } => {
            let expected = read_png(png).context("no Chrome reference; run chrome_refs")?;
            let actual = renderer.recipe(&fixture.path, root, fixture.size, state)?;
            Ok((verdict(fixture, &actual, &expected, false, settings)?, None))
        }
        Kind::Paint { png } => {
            let scene = PaintScene::read(&fixture.path)?;
            let resources = scene.resources(root)?;
            let raster = renderer.list(
                scene.list.clone(),
                resources.clone(),
                fixture.size,
                Route::Raster,
            )?;
            if settings.bless_paint {
                raster
                    .save(png)
                    .with_context(|| format!("writing {}", png.display()))?;
            }
            let expected = read_png(png).context("no reference image; bless the paint fixtures")?;
            let native = renderer.list(scene.list, resources, fixture.size, Route::Native)?;
            let native = match compare(&native, &expected, 0) {
                Ok(d) if d.within(fixture.tolerance) => Verdict::Pass,
                Ok(d) => Verdict::Fail(describe(d)),
                Err(e) => Verdict::Fail(e.to_string()),
            };
            Ok((
                verdict(fixture, &raster, &expected, false, settings)?,
                Some(native),
            ))
        }
    }
}

/// Reads a PNG as RGBA.
fn read_png(path: &Path) -> Result<RgbaImage> {
    Ok(image::open(path)
        .with_context(|| format!("reading {}", path.display()))?
        .to_rgba8())
}

fn describe(d: Difference) -> String {
    format!("{} pixels differ, by up to {}", d.pixels, d.max_difference)
}

/// Compares and, on a failure, writes the evidence.
fn verdict(
    fixture: &Fixture,
    actual: &RgbaImage,
    expected: &RgbaImage,
    mismatch: bool,
    settings: &Settings,
) -> Result<Verdict> {
    // Chrome's ghost band covers the last rows of its pictures, so those rows are left out
    // of the comparison: they are not part of the page.
    let (floor, skipped) = match fixture.kind {
        Kind::Chrome { png: _ } | Kind::Recipe { png: _, state: _ } => (RENDERER_NOISE, GHOST_ROWS),
        Kind::Wpt {
            reference: _,
            mismatch: _,
        }
        | Kind::Paint { png: _ } => (0, 0),
    };
    let verdict = match compare_above(actual, expected, floor, skipped) {
        Ok(d) if mismatch && !d.within(fixture.tolerance) => Verdict::Pass,
        Ok(_) if mismatch => Verdict::Fail("renders the same as its mismatch reference".into()),
        Ok(d) if d.within(fixture.tolerance) => Verdict::Pass,
        Ok(d) => Verdict::Fail(describe(d)),
        Err(e) => Verdict::Fail(e.to_string()),
    };
    if verdict != Verdict::Pass
        && let Some(dir) = &settings.diffs
    {
        write_evidence(dir, &fixture.id, actual, expected, skipped)?;
    }
    Ok(verdict)
}

/// Writes `<id>.actual.png`, `<id>.expected.png` and `<id>.diff.png` into `dir`, with the
/// id's `/` turned into `__` so every file lands in one flat directory.
///
/// The diff leaves out the bottom `skipped` rows, the ones the comparison left out.
///
/// # Errors
///
/// Returns an error when the directory or an image cannot be written.
pub fn write_evidence(
    dir: &Path,
    id: &str,
    actual: &RgbaImage,
    expected: &RgbaImage,
    skipped: u32,
) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let stem = id.replace('/', "__");
    for (suffix, image) in [
        ("actual", actual.clone()),
        ("expected", expected.clone()),
        ("diff", diff_image_above(actual, expected, skipped)),
    ] {
        let path = dir.join(format!("{stem}.{suffix}.png"));
        image
            .save(&path)
            .with_context(|| format!("writing {}", path.display()))?;
    }
    Ok(())
}
