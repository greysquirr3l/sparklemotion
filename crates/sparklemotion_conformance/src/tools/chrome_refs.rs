//! Takes the Chrome reference screenshots for `fixtures/chrome/` and `fixtures/recipes/`.
//!
//! ```text
//! cargo run -p sparklemotion_conformance --bin chrome_refs [-- <fixture id or path>...]
//! ```
//!
//! Each page is shot in the viewport it asks for (`<meta name=sparklemotion-size>`, else 800 by 600); see
//! [`sparklemotion_conformance::chrome`] for how. A recipe page is shot in the state it declares: Chrome
//! is given a copy of the page with the script that puts it there, because a command line cannot
//! scroll or type. Run it by hand and check the images in; CI never needs Chrome.
//!
//! Every page is shot twice. A page Chrome does not draw the same way twice, to within the
//! page's own tolerance, is not written out: a reference that moves cannot be compared with,
//! and the run says which pages those were.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use sparklemotion_conformance::chrome::{self, Profile};
use sparklemotion_conformance::compare::Tolerance;
use sparklemotion_conformance::fixture::{Kind, discover};
use sparklemotion_conformance::fixtures_dir;
use sparklemotion_conformance::recipe::staged_page;

fn main() -> Result<()> {
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let chrome = chrome::binary();
    let profile = Profile::new("chrome-refs");
    let scratch = Scratch::new("chrome-refs");
    let mut taken = 0_usize;
    let mut moving: Vec<String> = Vec::new();
    for fixture in discover(&fixtures_dir())? {
        let (png, state) = match &fixture.kind {
            Kind::Chrome { png } => (png, None),
            Kind::Recipe { png, state } => (png, Some(state)),
            _ => continue,
        };
        let named = wanted.is_empty()
            || wanted.iter().any(|w| {
                fixture.id == *w || fixture.id.starts_with(w) || fixture.path.ends_with(w)
            });
        if !named {
            continue;
        }
        // A recipe page is shot in the state it declares, so Chrome gets a copy of the page with
        // the script that puts it there.
        let staged = match state {
            Some(state) => Some(staged_page(&fixture.path, state)?),
            None => None,
        };
        let page = staged.as_deref().unwrap_or(&fixture.path);
        let same = shoot(
            &chrome,
            &profile,
            page,
            fixture.size,
            png,
            &scratch,
            fixture.tolerance,
        );
        if let Some(staged) = &staged
            && let Err(error) = fs::remove_file(staged)
        {
            eprintln!("could not remove {}: {error}", staged.display());
        }
        if same? {
            println!("{}", fixture.id);
            taken += 1;
        } else {
            eprintln!(
                "{}: Chrome did not draw the page the same way twice, so no reference was written",
                fixture.id
            );
            moving.push(fixture.id.clone());
        }
    }
    println!("{taken} references written");
    if !moving.is_empty() {
        bail!(
            "{} pages are not reproducible: {}",
            moving.len(),
            moving.join(", ")
        );
    }
    Ok(())
}

/// Pictures `page` twice and writes the picture to `png`, but only when Chrome drew the page
/// the same way both times.
///
/// # Errors
///
/// Returns an error when Chrome cannot be started, when it fails, or when its image is not the
/// size asked for.
fn shoot(
    chrome: &Path,
    profile: &Profile,
    page: &Path,
    size: (u32, u32),
    png: &Path,
    scratch: &Scratch,
    tolerance: Tolerance,
) -> Result<bool> {
    let first = scratch.path("first.png");
    let second = scratch.path("second.png");
    let same = chrome::reproducible(chrome, profile, page, size, &first, &second, tolerance)?;
    if same {
        fs::copy(&first, png).with_context(|| format!("writing {}", png.display()))?;
    }
    Ok(same)
}

/// A directory for the pictures Chrome takes on the way, so two of them can be compared before
/// one of them becomes the reference.
struct Scratch(PathBuf);

impl Scratch {
    /// A fresh directory under the temporary directory, named for `tool` and this process.
    fn new(tool: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "sparklemotion-{tool}-pictures-{}",
            std::process::id()
        ));
        if let Err(error) = std::fs::create_dir_all(&path) {
            eprintln!("could not create {}: {error}", path.display());
        }
        Self(path)
    }

    /// A path in the scratch directory.
    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if self.0.exists()
            && let Err(error) = std::fs::remove_dir_all(&self.0)
        {
            eprintln!("could not remove {}: {error}", self.0.display());
        }
    }
}
