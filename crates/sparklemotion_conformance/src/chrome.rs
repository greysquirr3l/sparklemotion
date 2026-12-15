//! Screenshots from headless Chrome, for the tools that compare Sparklemotion with it.
//!
//! It runs Chrome's own headless screenshot mode, so it needs no CDP client: one Chrome process
//! per page, at scale 1, sRGB, no scrollbars, with two seconds of virtual time so animations and
//! web fonts settle. Set `CHROME` to use another binary than the default Google Chrome install.
//! Nothing in CI needs Chrome; the tools that call this are run by hand.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};
use image::RgbaImage;

use crate::compare::{Tolerance, compare_above};
use crate::render::file_url;

/// Headless Chrome's narrowest window. A smaller `--window-size` still lays the page out this
/// wide and only crops the screenshot.
pub const MIN_WIDTH: u32 = 500;

/// The rows at the bottom of a headless Chrome screenshot that Chrome does not really draw.
///
/// Chrome 158 paints a copy of the page's top over the last rows of the window: a band that is
/// in every screenshot and whose height moves from run to run. Bands of 3, 4, 14, 16, 23 and 27
/// rows have been seen, so thirty-two is what is painted over: the row above the band is copied
/// down over it, and the rows it covers are left out of the comparisons. A band taller than this
/// shows: the two shots of such a page still differ, and the page is named by `chrome_refs`
/// rather than given a reference that moves.
pub const GHOST_ROWS: u32 = 32;

/// The channel difference below which two shots of one page are the same picture.
///
/// Chrome draws the same page a hundredth of a pixel to the left from one run to the next
/// when a scroll-driven animation samples the offset the compositor has rather than the one
/// the page asked for, and the antialiasing on the glyph edges under it turns with it. What
/// moves is a unit or two on an edge, not the page.
const ANTIALIASING_NOISE: u8 = 2;

/// The Chrome binary to run: `CHROME` when set, else the default install for the platform.
#[must_use]
pub fn binary() -> PathBuf {
    std::env::var_os("CHROME").map_or_else(default_binary, PathBuf::from)
}

fn default_binary() -> PathBuf {
    if cfg!(target_os = "macos") {
        PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
    } else if cfg!(target_os = "windows") {
        PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe")
    } else {
        PathBuf::from("google-chrome")
    }
}

/// A throwaway Chrome profile directory, removed when dropped, so a run neither reads nor
/// touches the user's own profile.
#[derive(Debug)]
pub struct Profile(PathBuf);

impl Profile {
    /// A fresh profile path under the temporary directory, named for `tool` and this process.
    #[must_use]
    pub fn new(tool: &str) -> Self {
        Self(std::env::temp_dir().join(format!("sparklemotion-{tool}-{}", std::process::id())))
    }

    /// The profile directory.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        if self.0.exists()
            && let Err(error) = std::fs::remove_dir_all(&self.0)
        {
            eprintln!("could not remove {}: {error}", self.0.display());
        }
    }
}

/// Pictures `page` twice and says whether Chrome drew it the same way both times.
///
/// The two pictures go to `first` and `second`, and the caller says where they go. A page
/// Chrome does not draw the same way twice - one with a scroll-driven animation that has not
/// settled when the picture is taken, say - gives two different pictures, and a reference
/// taken from it moves.
///
/// The two pictures are compared the way the reftest compares a rendering with its
/// reference: the same rows left out, the same noise on the antialiased edges, and the same
/// tolerance. Chrome does not always paint the same bytes twice for a page with a
/// scroll-driven animation, and a reference that moved by less than the page's own tolerance
/// is a reference the reftest compares the same way whichever picture was kept.
///
/// # Errors
///
/// Returns an error when Chrome cannot be started, when it fails, or when its image is not
/// `size`.
pub fn reproducible(
    chrome: &Path,
    profile: &Profile,
    page: &Path,
    size: (u32, u32),
    first: &Path,
    second: &Path,
    tolerance: Tolerance,
) -> Result<bool> {
    screenshot(chrome, profile, page, size, first)?;
    screenshot(chrome, profile, page, size, second)?;
    let one = image::open(first)
        .with_context(|| format!("reading {}", first.display()))?
        .to_rgba8();
    let two = image::open(second)
        .with_context(|| format!("reading {}", second.display()))?
        .to_rgba8();
    let difference = compare_above(&one, &two, ANTIALIASING_NOISE, GHOST_ROWS)
        .with_context(|| format!("comparing {} and {}", first.display(), second.display()))?;
    Ok(difference.within(tolerance))
}

/// Paints over the band Chrome leaves at the bottom of a screenshot.
///
/// The last [`GHOST_ROWS`] rows are replaced with the row above them, so the picture says what
/// the page looks like and two shots of one page come out the same. The rows the band covered
/// are not part of the page, so nothing is lost but the band.
///
/// A picture shorter than the band is left alone: there is no row above it to copy.
pub fn repair(picture: &mut RgbaImage) {
    let height = picture.height();
    if height <= GHOST_ROWS {
        return;
    }
    let source = height - GHOST_ROWS - 1;
    for x in 0..picture.width() {
        let pixel = *picture.get_pixel(x, source);
        for y in source + 1..height {
            picture.put_pixel(x, y, pixel);
        }
    }
}

/// Screenshots `page` in a `size` viewport into `png`, as RGBA, with the ghost band at the
/// bottom painted over.
///
/// # Errors
///
/// When the viewport is narrower than [`MIN_WIDTH`] (Chrome would lay the page out wider than
/// Sparklemotion), when Chrome cannot be started or fails, or when its image is not `size`.
pub fn screenshot(
    chrome: &Path,
    profile: &Profile,
    page: &Path,
    size: (u32, u32),
    png: &Path,
) -> Result<()> {
    let label = page.display();
    let page = std::fs::canonicalize(page).with_context(|| format!("finding {label}"))?;
    let (width, height) = size;
    if width < MIN_WIDTH {
        bail!(
            "{label}: Chrome lays out at least {MIN_WIDTH}px wide and crops the screenshot, so \
             a {width}px viewport would not match Sparklemotion's; use {MIN_WIDTH}px or more"
        );
    }
    let status = Command::new(chrome)
        .arg("--headless=new")
        .arg(format!("--user-data-dir={}", profile.path().display()))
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
            "Chrome failed on {label}: {}",
            String::from_utf8_lossy(&status.stderr)
        );
    }
    let shot = image::open(png).with_context(|| format!("reading {}", png.display()))?;
    if (shot.width(), shot.height()) != (width, height) {
        bail!(
            "{label}: Chrome drew {}x{}, expected {width}x{height}",
            shot.width(),
            shot.height()
        );
    }
    // Chrome writes RGB; the comparisons are in RGBA, so store it that way.
    let mut shot = shot.to_rgba8();
    // Chrome's ghost band is in every picture and moves from run to run, so paint over it
    // before the picture is stored or compared.
    repair(&mut shot);
    shot.save(png)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn the_repair_paints_the_band_over() {
        let height = 40_u32;
        let source = height - GHOST_ROWS - 1;
        let mut picture = RgbaImage::from_fn(4, height, |_, y| {
            Rgba([u8::try_from(y).unwrap_or(0), 0, 0, 255])
        });
        repair(&mut picture);
        let row = [u8::try_from(source).unwrap_or(0), 0, 0, 255];
        for y in source + 1..height {
            assert_eq!(
                picture.get_pixel(0, y).0,
                row,
                "row {y} is a copy of the row above the band"
            );
        }
        assert_eq!(picture.get_pixel(0, source).0, row, "the row is kept");
    }

    #[test]
    fn a_picture_shorter_than_the_band_is_left_alone() {
        let mut picture = RgbaImage::from_fn(2, GHOST_ROWS, |_, y| {
            Rgba([u8::try_from(y).unwrap_or(0), 0, 0, 255])
        });
        let before = picture.clone();
        repair(&mut picture);
        assert_eq!(picture, before);
    }

    #[test]
    fn a_profile_is_removed_when_dropped() {
        let profile = Profile::new("chrome-test");
        let path = profile.path().to_path_buf();
        std::fs::create_dir_all(&path).expect("creates");
        drop(profile);
        assert!(!path.exists());
    }

    #[test]
    fn a_viewport_narrower_than_chrome_lays_out_is_refused() {
        let profile = Profile::new("chrome-test-narrow");
        let page = std::env::temp_dir().join("sparklemotion-chrome-narrow.html");
        std::fs::write(&page, "<p>x</p>").expect("writes");
        let refused = screenshot(
            Path::new("/no/chrome/here"),
            &profile,
            &page,
            (MIN_WIDTH - 1, 100),
            &std::env::temp_dir().join("sparklemotion-chrome-narrow.png"),
        );
        std::fs::remove_file(&page).expect("removes");
        let message = refused.map_err(|e| e.to_string()).err().unwrap_or_default();
        assert!(message.contains("at least 500px"), "{message}");
    }
}
