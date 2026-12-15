//! Surveys a folder of HTML pages against Chrome.
//!
//! ```text
//! cargo run -p sparklemotion_conformance --bin survey -- <pages> <out> [--chrome] [--refresh] [name...]
//! ```
//!
//! For each `<pages>/<stem>.html` (or only those whose stem contains one of the names) it renders
//! the page through Sparklemotion into `<out>/<stem>.sparklemotion.png`, at the size the page asks for (`<meta
//! name=sparklemotion-size>`, else 800 by 600). When `<out>/<stem>.chrome.png` exists it writes
//! `<stem>.sbs.png` (Sparklemotion left, Chrome right) and `<stem>.diff.png`. `--chrome` screenshots the
//! pages that have no Chrome image yet, `--refresh` retakes them all (see
//! [`sparklemotion_conformance::chrome`]).
//!
//! It prints one tab-separated row per page (difference, the engine's diagnostics, why items go
//! to the CPU rasteriser, resources that failed to load) and a summary, and writes the rows to
//! `<out>/survey.tsv`. Files the pages load are read from `<pages>`. Rendering needs macOS.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use image::RgbaImage;
use sparklemotion_conformance::chrome::{self, GHOST_ROWS, Profile};
use sparklemotion_conformance::compare::{RENDERER_NOISE, compare_above, diff_image_above};
use sparklemotion_conformance::fixture::page_size;
use sparklemotion_conformance::render::Renderer;
use sparklemotion_conformance::survey::{
    HEADER, Row, Verdict, engine_notes, pages, percent_of, side_by_side, summary,
};

/// How many of the worst pages the summary names.
const WORST: usize = 5;

/// When to take Chrome screenshots.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shots {
    /// Only use the ones already in the output folder.
    Never,
    /// Take the missing ones.
    Missing,
    /// Retake every one.
    All,
}

struct Args {
    pages: PathBuf,
    out: PathBuf,
    shots: Shots,
    wanted: Vec<String>,
}

fn args() -> Result<Args> {
    let mut shots = Shots::Never;
    let mut positional = Vec::new();
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--chrome" => shots = shots.max_with(Shots::Missing),
            "--refresh" => shots = Shots::All,
            "-h" | "--help" => {
                println!("survey <pages> <out> [--chrome] [--refresh] [name...]");
                std::process::exit(0);
            }
            flag if flag.starts_with("--") => bail!("unknown flag {flag}"),
            _ => positional.push(arg),
        }
    }
    let mut positional = positional.into_iter();
    let usage = "usage: survey <pages> <out> [--chrome] [--refresh] [name...]";
    Ok(Args {
        pages: positional.next().context(usage)?.into(),
        out: positional.next().context(usage)?.into(),
        shots,
        wanted: positional.collect(),
    })
}

impl Shots {
    const fn max_with(self, other: Self) -> Self {
        match (self, other) {
            (Self::All, _) | (_, Self::All) => Self::All,
            (Self::Missing, _) | (_, Self::Missing) => Self::Missing,
            (Self::Never, Self::Never) => Self::Never,
        }
    }
}

/// The Chrome image for a page, taking it first when `shots` says to.
fn chrome_image(
    shots: Shots,
    profile: &Profile,
    page: &Path,
    size: (u32, u32),
    png: &Path,
) -> Result<Option<RgbaImage>> {
    let take = match shots {
        Shots::Never => false,
        Shots::Missing => !png.exists(),
        Shots::All => true,
    };
    if take {
        chrome::screenshot(&chrome::binary(), profile, page, size, png)?;
    }
    if !png.exists() {
        return Ok(None);
    }
    let image = image::open(png).with_context(|| format!("reading {}", png.display()))?;
    Ok(Some(image.to_rgba8()))
}

/// Renders, compares and notes one page.
fn survey(args: &Args, renderer: &mut Renderer, profile: &Profile, page: &Path) -> Result<Row> {
    let stem = page
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .context("a page without a name")?;
    let html =
        std::fs::read_to_string(page).with_context(|| format!("reading {}", page.display()))?;
    let size = page_size(&html)?;
    let notes = engine_notes(page, &args.pages).map_err(|e| format!("{e:#}"));
    let out = |suffix: &str| args.out.join(format!("{stem}.{suffix}.png"));
    let verdict = match renderer.html(page, &args.pages, size) {
        Err(error) => Verdict::RenderError(format!("{error:#}")),
        Ok(engine) => {
            engine.save(out("sparklemotion"))?;
            match chrome_image(args.shots, profile, page, size, &out("chrome")) {
                Err(error) => Verdict::ChromeError(format!("{error:#}")),
                Ok(None) => Verdict::NoChrome,
                Ok(Some(chrome)) => {
                    side_by_side(&engine, &chrome).save(out("sbs"))?;
                    match compare_above(&engine, &chrome, RENDERER_NOISE, GHOST_ROWS) {
                        Err(mismatch) => Verdict::SizeMismatch(mismatch.to_string()),
                        Ok(difference) => {
                            diff_image_above(&engine, &chrome, GHOST_ROWS).save(out("diff"))?;
                            Verdict::Diff {
                                percent: percent_of(difference.pixels, size),
                                max: difference.max_difference,
                            }
                        }
                    }
                }
            }
        }
    };
    Ok(Row {
        page: stem,
        verdict,
        notes,
    })
}

fn main() -> Result<()> {
    let args = args()?;
    std::fs::create_dir_all(&args.out)
        .with_context(|| format!("creating {}", args.out.display()))?;
    let pages = pages(&args.pages, &args.wanted)?;
    if pages.is_empty() {
        bail!("no matching .html pages in {}", args.pages.display());
    }
    let mut renderer = Renderer::new()?;
    let profile = Profile::new("survey");
    let mut rows = Vec::new();
    let mut tsv = format!("{HEADER}\n");
    println!("{HEADER}");
    for page in &pages {
        let row = survey(&args, &mut renderer, &profile, page)?;
        let line = row.tsv();
        println!("{line}");
        tsv.push_str(&line);
        tsv.push('\n');
        rows.push(row);
    }
    let table = args.out.join("survey.tsv");
    std::fs::write(&table, tsv).with_context(|| format!("writing {}", table.display()))?;
    println!("{}", summary(&rows, WORST));
    Ok(())
}
