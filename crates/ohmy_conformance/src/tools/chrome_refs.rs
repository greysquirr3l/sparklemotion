//! Takes the Chrome reference screenshots for `fixtures/chrome/`.
//!
//! ```text
//! cargo run -p ohmy_conformance --bin chrome_refs [-- <fixture id or path>...]
//! ```
//!
//! It runs Chrome's own headless screenshot mode, so it needs no CDP client: one Chrome process
//! per page, at scale 1, sRGB, no scrollbars, in the viewport the page asks for (`<meta
//! name=ohmy-size>`, else 800 by 600). Set `CHROME` to use another binary than the default
//! Google Chrome install. Run it by hand and check the images in; CI never needs Chrome.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};
use ohmy_conformance::fixture::{Fixture, Kind, discover};
use ohmy_conformance::fixtures_dir;
use ohmy_conformance::render::file_url;

/// Headless Chrome's narrowest window. A smaller `--window-size` still lays the page out this
/// wide and only crops the screenshot.
const MIN_WIDTH: u32 = 500;

/// Where Chrome lives when `CHROME` does not say.
fn default_chrome() -> PathBuf {
    if cfg!(target_os = "macos") {
        PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
    } else if cfg!(target_os = "windows") {
        PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe")
    } else {
        PathBuf::from("google-chrome")
    }
}

/// Screenshots one page into its reference PNG.
fn shoot(chrome: &Path, profile: &Path, fixture: &Fixture, png: &Path) -> Result<()> {
    let page = std::fs::canonicalize(&fixture.path)?;
    let (width, height) = fixture.size;
    if width < MIN_WIDTH {
        bail!(
            "{}: Chrome lays out at least {MIN_WIDTH}px wide and crops the screenshot, so a \
             {width}px viewport would not match ohmy's; use {MIN_WIDTH}px or more",
            fixture.id
        );
    }
    let status = Command::new(chrome)
        .arg("--headless=new")
        .arg(format!("--user-data-dir={}", profile.display()))
        .args([
            "--no-first-run",
            "--disable-gpu",
            "--hide-scrollbars",
            "--force-device-scale-factor=1",
            "--force-color-profile=srgb",
            "--default-background-color=ffffffff",
            "--allow-file-access-from-files",
            "--run-all-compositor-stages-before-draw",
            "--virtual-time-budget=2000",
        ])
        .arg(format!("--window-size={width},{height}"))
        .arg(format!("--screenshot={}", png.display()))
        .arg(file_url(&page))
        .output()
        .with_context(|| format!("starting {}", chrome.display()))?;
    if !status.status.success() {
        bail!(
            "Chrome failed on {}: {}",
            fixture.id,
            String::from_utf8_lossy(&status.stderr)
        );
    }
    let shot = image::open(png).with_context(|| format!("reading {}", png.display()))?;
    if (shot.width(), shot.height()) != (width, height) {
        bail!(
            "{}: Chrome drew {}x{}, expected {width}x{height}",
            fixture.id,
            shot.width(),
            shot.height()
        );
    }
    // Chrome writes RGB; the harness compares RGBA, so store it that way.
    shot.to_rgba8().save(png)?;
    Ok(())
}

fn main() -> Result<()> {
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let chrome = std::env::var_os("CHROME").map_or_else(default_chrome, PathBuf::from);
    let profile = std::env::temp_dir().join(format!("ohmy-chrome-refs-{}", std::process::id()));
    let root = fixtures_dir();
    let mut taken = 0_usize;
    for fixture in discover(&root)? {
        let Kind::Chrome { png } = &fixture.kind else {
            continue;
        };
        let named = wanted.is_empty()
            || wanted
                .iter()
                .any(|w| fixture.id == *w || fixture.path.ends_with(w));
        if !named {
            continue;
        }
        shoot(&chrome, &profile, &fixture, png)?;
        println!("{}", fixture.id);
        taken += 1;
    }
    if profile.exists() {
        std::fs::remove_dir_all(&profile)
            .with_context(|| format!("removing {}", profile.display()))?;
    }
    println!("{taken} references written");
    Ok(())
}
