//! The pieces of the `survey` tool: render a folder of pages through Sparklemotion, compare each with a
//! Chrome screenshot, and report what the engine and the painter said about it.
//!
//! A survey is for pages that are not fixtures (a CSS demo site, a bug report, a set of minimal
//! repros) and that nobody wants to bless: it measures how far Sparklemotion is from Chrome and says why,
//! and the side-by-side images show where.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use image::{Rgba, RgbaImage};
use sparklemotion::adapters::primary::document::HtmlDocument;
use sparklemotion::adapters::secondary::engine::{EngineDocument, EngineOptions, FileLoader};
use sparklemotion::domain::classifier::{Decision, classify_list};

use crate::render::file_url;

/// How many times a page is resolved while it still waits for images, fonts or stylesheets.
const RESOLVES: usize = 4;

/// The gap between the two halves of a side-by-side image, in pixels.
const GAP: u32 = 10;

/// The colour of that gap, chosen to stand out from any page.
const GAP_COLOUR: Rgba<u8> = Rgba([255, 0, 255, 255]);

/// The columns of [`Row::tsv`], tab-separated.
pub const HEADER: &str = "page\tdiff%\tmax\tdiagnostics\traster\tload errors\titems";

/// What the engine reports about one page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EngineNotes {
    /// Each display-list diagnostic as `Kind×count`, sorted.
    pub diagnostics: Vec<String>,
    /// Each distinct reason an item goes to the CPU rasteriser, sorted.
    pub raster: Vec<String>,
    /// Each resource that failed to load.
    pub load_errors: Vec<String>,
    /// The number of display items.
    pub items: usize,
}

/// Loads `page` the way the GPUI document view does (its capabilities, files under `root`), and
/// collects what the engine and the classifier report about it.
///
/// # Errors
///
/// When the page cannot be read, parsed, resolved or built into a display list.
pub fn engine_notes(page: &Path, root: &Path) -> Result<EngineNotes> {
    let html =
        std::fs::read_to_string(page).with_context(|| format!("reading {}", page.display()))?;
    let options = EngineOptions::default()
        .with_capabilities(HtmlDocument::capabilities())
        .with_base_url(file_url(&std::fs::canonicalize(page)?))
        .with_loader(FileLoader::new(root)?);
    let mut doc = EngineDocument::from_html(&html, options)?;
    for _ in 0..RESOLVES {
        doc.resolve(0.0)?;
        if !doc.has_pending_resources() {
            break;
        }
    }
    let build = doc.build_display_list()?;
    let diagnostics: BTreeSet<String> = build
        .diagnostics
        .iter()
        .map(|d| format!("{:?}×{}", d.kind, d.count))
        .collect();
    let raster: BTreeSet<String> = classify_list(&build.list.resolved())
        .into_iter()
        .filter_map(|decision| match decision {
            Decision::Raster(reason) => Some(format!("{reason:?}")),
            Decision::Native => None,
        })
        .collect();
    Ok(EngineNotes {
        diagnostics: diagnostics.into_iter().collect(),
        raster: raster.into_iter().collect(),
        load_errors: doc
            .take_resource_errors()
            .iter()
            .map(ToString::to_string)
            .collect(),
        items: build.list.items().len(),
    })
}

/// How a page's Sparklemotion rendering compares with Chrome's.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Both rendered at the same size.
    Diff {
        /// The share of pixels that differ by more than renderer noise, in percent.
        percent: f64,
        /// The largest channel difference.
        max: u8,
    },
    /// There is no Chrome screenshot to compare with.
    NoChrome,
    /// The two images are different sizes.
    SizeMismatch(String),
    /// Chrome could not screenshot the page.
    ChromeError(String),
    /// Sparklemotion could not render the page.
    RenderError(String),
}

/// The share of a `size` image that `pixels` is, in percent.
#[must_use]
pub fn percent_of(pixels: usize, size: (u32, u32)) -> f64 {
    let total = f64::from(size.0) * f64::from(size.1);
    if total == 0.0 {
        return 0.0;
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "a page's pixel count is far below 2^52"
    )]
    let pixels = pixels as f64;
    pixels * 100.0 / total
}

/// One page of a survey.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// The page's file stem.
    pub page: String,
    /// How it compares with Chrome.
    pub verdict: Verdict,
    /// What the engine said, or why it could not load the page.
    pub notes: Result<EngineNotes, String>,
}

impl Row {
    /// The row as one tab-separated line under [`HEADER`].
    #[must_use]
    pub fn tsv(&self) -> String {
        let (diff, max) = match &self.verdict {
            Verdict::Diff { percent, max } => (format!("{percent:.1}"), max.to_string()),
            Verdict::NoChrome => ("no chrome".to_owned(), "-".to_owned()),
            Verdict::SizeMismatch(why) => ("size".to_owned(), clean(why)),
            Verdict::ChromeError(why) => ("chrome error".to_owned(), clean(why)),
            Verdict::RenderError(why) => ("render error".to_owned(), clean(why)),
        };
        let notes = match &self.notes {
            Ok(notes) => format!(
                "{}\t{}\t{}\t{}",
                notes.diagnostics.join(","),
                notes.raster.join(","),
                clean(&notes.load_errors.join(" | ")),
                notes.items
            ),
            Err(why) => format!("engine error\t\t{}\t-", clean(why)),
        };
        format!("{}\t{diff}\t{max}\t{notes}", self.page)
    }
}

/// `text` on one line with no tabs, so it stays inside its TSV column.
fn clean(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A closing summary: how many pages compared, their mean difference, and the worst `worst`.
#[must_use]
pub fn summary(rows: &[Row], worst: usize) -> String {
    let mut compared: Vec<(&str, f64)> = rows
        .iter()
        .filter_map(|row| match row.verdict {
            Verdict::Diff { percent, max: _ } => Some((row.page.as_str(), percent)),
            _ => None,
        })
        .collect();
    let failed = rows
        .iter()
        .filter(|row| {
            matches!(
                row.verdict,
                Verdict::RenderError(_) | Verdict::ChromeError(_)
            ) || row.notes.is_err()
        })
        .count();
    let errors = if failed > 0 {
        format!(", {failed} with errors")
    } else {
        String::new()
    };
    let counted = format!(
        "{} pages, {} compared with Chrome{errors}",
        rows.len(),
        compared.len()
    );
    if compared.is_empty() {
        return counted;
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "a survey has far fewer than 2^52 pages"
    )]
    let mean = compared.iter().map(|(_, p)| p).sum::<f64>() / compared.len() as f64;
    compared.sort_by(|a, b| b.1.total_cmp(&a.1));
    let worst: Vec<String> = compared
        .iter()
        .take(worst)
        .map(|(page, percent)| format!("{page} {percent:.1}%"))
        .collect();
    format!(
        "{counted}; mean difference {mean:.1}%; worst: {}",
        worst.join(", ")
    )
}

/// The HTML pages in `dir`, sorted, keeping those whose stem contains one of `wanted` (all of
/// them when `wanted` is empty).
///
/// # Errors
///
/// When `dir` cannot be read.
pub fn pages(dir: &Path, wanted: &[String]) -> Result<Vec<PathBuf>> {
    let mut pages = Vec::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path.extension().is_none_or(|x| x != "html") {
            continue;
        }
        let stem = path.file_stem().map(|s| s.to_string_lossy());
        let named = wanted.is_empty()
            || stem.is_some_and(|stem| wanted.iter().any(|w| stem.contains(w.as_str())));
        if named {
            pages.push(path);
        }
    }
    pages.sort();
    Ok(pages)
}

/// Sparklemotion on the left and Chrome on the right, with a magenta gap between them.
#[must_use]
pub fn side_by_side(engine: &RgbaImage, chrome: &RgbaImage) -> RgbaImage {
    let width = engine.width() + GAP + chrome.width();
    let height = engine.height().max(chrome.height());
    let mut out = RgbaImage::from_pixel(width, height, GAP_COLOUR);
    for (x, y, pixel) in engine.enumerate_pixels() {
        out.put_pixel(x, y, *pixel);
    }
    let right = engine.width() + GAP;
    for (x, y, pixel) in chrome.enumerate_pixels() {
        out.put_pixel(right + x, y, *pixel);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(page: &str, verdict: Verdict) -> Row {
        Row {
            page: page.to_owned(),
            verdict,
            notes: Ok(EngineNotes::default()),
        }
    }

    #[test]
    fn side_by_side_puts_the_engine_left_and_chrome_right() {
        let engine = RgbaImage::from_pixel(4, 3, Rgba([1, 1, 1, 255]));
        let chrome = RgbaImage::from_pixel(5, 6, Rgba([2, 2, 2, 255]));
        let both = side_by_side(&engine, &chrome);
        assert_eq!(both.dimensions(), (4 + GAP + 5, 6));
        assert_eq!(*both.get_pixel(0, 0), Rgba([1, 1, 1, 255]));
        assert_eq!(*both.get_pixel(4, 0), GAP_COLOUR);
        assert_eq!(*both.get_pixel(4 + GAP, 5), Rgba([2, 2, 2, 255]));
        assert_eq!(*both.get_pixel(0, 5), GAP_COLOUR, "below the shorter half");
    }

    #[test]
    fn the_difference_is_a_share_of_the_page_size() {
        assert!((percent_of(4_800, (800, 600)) - 1.0).abs() < 1e-9);
        assert!((percent_of(5, (10, 10)) - 5.0).abs() < 1e-9);
        assert!(percent_of(3, (0, 10)).abs() < f64::EPSILON);
    }

    #[test]
    fn a_row_keeps_to_its_columns() {
        let mut ok = row(
            "card",
            Verdict::Diff {
                percent: 12.345,
                max: 200,
            },
        );
        ok.notes = Ok(EngineNotes {
            diagnostics: vec!["Unsupported×2".to_owned()],
            raster: vec!["Filter".to_owned(), "Mask".to_owned()],
            load_errors: vec!["not\tfound:\n a.png".to_owned()],
            items: 7,
        });
        assert_eq!(
            ok.tsv(),
            "card\t12.3\t200\tUnsupported×2\tFilter,Mask\tnot found: a.png\t7"
        );
        let mut broken = row("bad", Verdict::RenderError("no\nGPU".to_owned()));
        broken.notes = Err("parse\tfailed".to_owned());
        assert_eq!(
            broken.tsv(),
            "bad\trender error\tno GPU\tengine error\t\tparse failed\t-"
        );
        for line in [ok.tsv(), broken.tsv()] {
            assert_eq!(line.split('\t').count(), HEADER.split('\t').count());
        }
    }

    #[test]
    fn the_summary_averages_the_compared_pages_and_names_the_worst() {
        let rows = [
            row(
                "a",
                Verdict::Diff {
                    percent: 10.0,
                    max: 9,
                },
            ),
            row(
                "b",
                Verdict::Diff {
                    percent: 30.0,
                    max: 9,
                },
            ),
            row("c", Verdict::NoChrome),
            row("e", Verdict::ChromeError("too narrow".to_owned())),
            row("d", Verdict::RenderError("x".to_owned())),
        ];
        assert_eq!(
            summary(&rows, 1),
            "5 pages, 2 compared with Chrome, 2 with errors; mean difference 20.0%; worst: b 30.0%"
        );
        assert_eq!(summary(&[], 3), "0 pages, 0 compared with Chrome");
    }

    #[test]
    fn pages_are_the_named_html_files_in_order() -> Result<()> {
        let dir =
            std::env::temp_dir().join(format!("sparklemotion-survey-pages-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        for name in ["b.html", "a.html", "a-two.html", "notes.txt"] {
            std::fs::write(dir.join(name), "")?;
        }
        let names = |wanted: &[String]| -> Result<Vec<String>> {
            Ok(pages(&dir, wanted)?
                .iter()
                .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                .collect())
        };
        assert_eq!(names(&[])?, ["a-two.html", "a.html", "b.html"]);
        assert_eq!(names(&["two".to_owned()])?, ["a-two.html"]);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn engine_notes_report_raster_reasons_and_missing_files() -> Result<()> {
        let dir =
            std::env::temp_dir().join(format!("sparklemotion-survey-notes-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let page = dir.join("p.html");
        std::fs::write(
            &page,
            "<div style='width:50px;height:50px;background:red;filter:blur(2px)'></div>\
             <img src=missing.png>",
        )?;
        let notes = engine_notes(&page, &dir)?;
        std::fs::remove_dir_all(&dir)?;
        assert!(notes.items > 0);
        assert!(
            !notes.raster.is_empty(),
            "the blur is rasterised: {notes:?}"
        );
        assert!(
            notes.load_errors.iter().any(|e| e.contains("missing.png")),
            "{notes:?}"
        );
        Ok(())
    }
}
