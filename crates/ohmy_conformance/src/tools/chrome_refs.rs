//! Takes the Chrome reference screenshots for `fixtures/chrome/` and `fixtures/recipes/`.
//!
//! ```text
//! cargo run -p ohmy_conformance --bin chrome_refs [-- <fixture id or path>...]
//! ```
//!
//! Each page is shot in the viewport it asks for (`<meta name=ohmy-size>`, else 800 by 600); see
//! [`ohmy_conformance::chrome`] for how. A recipe page is shot in the state it declares: Chrome
//! is given a copy of the page with the script that puts it there, because a command line cannot
//! scroll or type. Run it by hand and check the images in; CI never needs Chrome.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use ohmy_conformance::chrome::{self, Profile};
use ohmy_conformance::fixture::{Kind, discover};
use ohmy_conformance::fixtures_dir;
use ohmy_conformance::recipe::{State, with_script};

fn main() -> Result<()> {
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let chrome = chrome::binary();
    let profile = Profile::new("chrome-refs");
    let mut taken = 0_usize;
    for fixture in discover(&fixtures_dir())? {
        let (png, state) = match &fixture.kind {
            Kind::Chrome { png } => (png, None),
            Kind::Recipe { png, state } => (png, Some(state)),
            _ => continue,
        };
        let named = wanted.is_empty()
            || wanted
                .iter()
                .any(|w| fixture.id == *w || fixture.id.starts_with(w) || fixture.path.ends_with(w));
        if !named {
            continue;
        }
        match state {
            Some(state) => {
                let page = staged(&fixture.path, state)?;
                let shot = chrome::screenshot(&chrome, &profile, &page, fixture.size, png);
                if let Err(error) = fs::remove_file(&page) {
                    eprintln!("could not remove {}: {error}", page.display());
                }
                shot?;
            }
            None => chrome::screenshot(&chrome, &profile, &fixture.path, fixture.size, png)?,
        }
        println!("{}", fixture.id);
        taken += 1;
    }
    println!("{taken} references written");
    Ok(())
}

/// A copy of `page` with the script that puts it into `state`, next to the page so its
/// relative links still resolve, and with a name the fixture discovery does not pick up.
fn staged(page: &Path, state: &State) -> Result<PathBuf> {
    let html = fs::read_to_string(page).with_context(|| format!("reading {}", page.display()))?;
    let staged = page.with_extension("chrome.htm");
    fs::write(&staged, with_script(&html, state))
        .with_context(|| format!("writing {}", staged.display()))?;
    Ok(staged)
}
