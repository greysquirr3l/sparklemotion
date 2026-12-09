//! Takes the Chrome reference screenshots for `fixtures/chrome/`.
//!
//! ```text
//! cargo run -p ohmy_conformance --bin chrome_refs [-- <fixture id or path>...]
//! ```
//!
//! Each page is shot in the viewport it asks for (`<meta name=ohmy-size>`, else 800 by 600); see
//! [`ohmy_conformance::chrome`] for how. Run it by hand and check the images in; CI never needs
//! Chrome.

use anyhow::Result;
use ohmy_conformance::chrome::{self, Profile};
use ohmy_conformance::fixture::{Kind, discover};
use ohmy_conformance::fixtures_dir;

fn main() -> Result<()> {
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let chrome = chrome::binary();
    let profile = Profile::new("chrome-refs");
    let mut taken = 0_usize;
    for fixture in discover(&fixtures_dir())? {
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
        chrome::screenshot(&chrome, &profile, &fixture.path, fixture.size, png)?;
        println!("{}", fixture.id);
        taken += 1;
    }
    println!("{taken} references written");
    Ok(())
}
