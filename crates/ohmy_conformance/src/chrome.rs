//! Screenshots from headless Chrome, for the tools that compare ohmy with it.
//!
//! It runs Chrome's own headless screenshot mode, so it needs no CDP client: one Chrome process
//! per page, at scale 1, sRGB, no scrollbars, with two seconds of virtual time so animations and
//! web fonts settle. Set `CHROME` to use another binary than the default Google Chrome install.
//! Nothing in CI needs Chrome; the tools that call this are run by hand.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};

use crate::render::file_url;

/// Headless Chrome's narrowest window. A smaller `--window-size` still lays the page out this
/// wide and only crops the screenshot.
pub const MIN_WIDTH: u32 = 500;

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
        Self(std::env::temp_dir().join(format!("ohmy-{tool}-{}", std::process::id())))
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
) -> Result<bool> {
    screenshot(chrome, profile, page, size, first)?;
    screenshot(chrome, profile, page, size, second)?;
    let one = std::fs::read(first).with_context(|| format!("reading {}", first.display()))?;
    let two = std::fs::read(second).with_context(|| format!("reading {}", second.display()))?;
    Ok(one == two)
}

/// Screenshots `page` in a `size` viewport into `png`, as RGBA.
///
/// # Errors
///
/// When the viewport is narrower than [`MIN_WIDTH`] (Chrome would lay the page out wider than
/// ohmy), when Chrome cannot be started or fails, or when its image is not `size`.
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
             a {width}px viewport would not match ohmy's; use {MIN_WIDTH}px or more"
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
    shot.to_rgba8().save(png)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let page = std::env::temp_dir().join("ohmy-chrome-narrow.html");
        std::fs::write(&page, "<p>x</p>").expect("writes");
        let refused = screenshot(
            Path::new("/no/chrome/here"),
            &profile,
            &page,
            (MIN_WIDTH - 1, 100),
            &std::env::temp_dir().join("ohmy-chrome-narrow.png"),
        );
        std::fs::remove_file(&page).expect("removes");
        let message = refused.map_err(|e| e.to_string()).err().unwrap_or_default();
        assert!(message.contains("at least 500px"), "{message}");
    }
}
