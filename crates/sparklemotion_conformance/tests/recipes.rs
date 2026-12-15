//! The recipe fixtures: the guides' pages, the states they are compared in, and the
//! accessibility checklist the guides carry.

use anyhow::bail;
use sparklemotion_conformance::chrome::{self, Profile};
use sparklemotion_conformance::fixture::{Kind, discover, start_tags};
use sparklemotion_conformance::fixtures_dir;
use sparklemotion_conformance::recipe::{State, staged_page};

/// The recipes the three guides are copied into.
const GUIDES: [&str; 3] = [
    "recipes/collapsing-header.html",
    "recipes/floating-label-input.html",
    "recipes/split-button.html",
];

/// The page whose Chrome reference used to move: the offset it asks for is where the app
/// bar's collapse ends, so a scroll Chrome animates towards its target reads short.
const SCROLLED: &str = "recipes/collapsing-header-scroll-100.html";

/// The fixtures of the recipes area, by id, with their state and their markup.
fn recipes() -> anyhow::Result<Vec<(String, State, String)>> {
    discover(&fixtures_dir())?
        .into_iter()
        .filter(|fixture| fixture.area == "recipes")
        .map(|fixture| -> anyhow::Result<_> {
            let Kind::Recipe { state, png: _ } = &fixture.kind else {
                bail!("{} is not a recipe", fixture.id);
            };
            let html = std::fs::read_to_string(&fixture.path)?;
            Ok((fixture.id.clone(), state.clone(), html))
        })
        .collect()
}

#[test]
fn recipes_the_guides_are_fixtures_with_their_states() {
    let found = recipes().expect("discovers the fixtures");
    assert!(
        found.len() >= GUIDES.len(),
        "every guide is a fixture: {:?}",
        found.iter().map(|(id, _, _)| id).collect::<Vec<_>>()
    );
    for guide in GUIDES {
        assert!(
            found.iter().any(|(id, _, _)| id == guide),
            "{guide} is a fixture"
        );
    }
}

#[test]
fn recipes_the_collapsing_header_is_compared_at_four_scroll_offsets() {
    let found = recipes().expect("discovers the fixtures");
    let offsets: Vec<f32> = found
        .iter()
        .filter(|(id, _, _)| id.starts_with("recipes/collapsing-header"))
        .filter_map(|(_, state, _)| match state.steps.as_slice() {
            [
                sparklemotion_conformance::recipe::Step::Scroll {
                    offset,
                    selector: _,
                },
            ] => Some(*offset),
            _ => None,
        })
        .collect();
    let mut offsets = offsets;
    offsets.sort_by(f32::total_cmp);
    assert_eq!(
        offsets,
        vec![0.0, 50.0, 100.0, 200.0],
        "the bar is compared at rest, halfway, collapsed and past the end"
    );
}

#[test]
fn recipes_the_field_is_compared_empty_focused_and_filled() {
    let found = recipes().expect("discovers the fixtures");
    let states: Vec<String> = found
        .iter()
        .filter(|(id, _, _)| id.starts_with("recipes/floating-label-input"))
        .map(|(id, state, _)| format!("{id}: {}", state.steps.len()))
        .collect();
    assert!(
        states.iter().any(|s| s.ends_with(": 0")),
        "the field at rest: {states:?}"
    );
    assert!(
        states.iter().any(|s| s.ends_with(": 1")),
        "the field with the focus and the field with text: {states:?}"
    );
}

#[test]
fn recipes_the_menu_is_compared_closed_and_open() {
    let found = recipes().expect("discovers the fixtures");
    let open: Vec<&String> = found
        .iter()
        .filter(|(id, _, _)| id.starts_with("recipes/split-button"))
        .filter(|(_, state, _)| !state.steps.is_empty())
        .map(|(id, _, _)| id)
        .collect();
    assert_eq!(
        open,
        vec!["recipes/split-button-open.html"],
        "the menu with the popover open"
    );
}

#[test]
fn recipes_every_recipe_has_a_chrome_reference() {
    for (id, _, _) in recipes().expect("discovers the fixtures") {
        let png = sparklemotion_conformance::fixture::reference_png(&fixtures_dir().join(&id));
        if cfg!(target_os = "macos") {
            assert!(png.exists(), "{id} has a Chrome reference");
        } else {
            assert!(
                !png.exists(),
                "{id} has no reference on this platform yet; the report says so"
            );
        }
    }
}

/// A Chrome reference has to be the same picture twice.
///
/// A reference is a picture of a page Chrome drew, and a picture of a page Chrome draws
/// two ways is no reference: the reftest then passes or fails depending on which of the
/// two was kept. `chrome_refs` refuses to write such a reference; this test refuses to let
/// one in.
///
/// The two shots are compared the way the reftest compares a rendering with its reference:
/// the page's own tolerance, the same rows left out and the same noise on the antialiased
/// edges. Chrome's compositor lands a programmatic scroll a fraction of a pixel short of
/// where the script put it, and the antialiasing on the glyph edges under it turns with it,
/// so the two shots are not always the same bytes; what they must be is the same picture
/// to within what the page declares.
///
/// One page is checked, the one that broke. `chrome_refs` shoots every page twice anyway,
/// and each shot is a Chrome start, so ten pages would cost the macOS suite a minute it
/// does not need to spend.
#[test]
fn recipes_the_chrome_reference_of_a_scrolled_page_is_the_same_picture_twice() {
    if !cfg!(target_os = "macos") {
        // CI has no Chrome; the references are taken by hand on macOS.
        return;
    }
    let fixture = discover(&fixtures_dir())
        .expect("discovers the fixtures")
        .into_iter()
        .find(|fixture| fixture.id == SCROLLED)
        .expect("the scrolled page is a fixture");
    let Kind::Recipe { state, png: _ } = &fixture.kind else {
        panic!("{SCROLLED} is a recipe");
    };
    let staged = staged_page(&fixture.path, state).expect("stages the page");
    let profile = Profile::new("recipes-ref");
    let scratch = std::env::temp_dir().join(format!(
        "sparklemotion-recipes-shots-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&scratch).expect("creates the scratch directory");
    let first = scratch.join("first.png");
    let second = scratch.join("second.png");
    let same = chrome::reproducible(
        &chrome::binary(),
        &profile,
        &staged,
        fixture.size,
        &first,
        &second,
        fixture.tolerance,
    );
    // The staged page and the pictures are scratch, and go whether the two agree or not.
    std::fs::remove_file(&staged).expect("removes the staged page");
    std::fs::remove_dir_all(&scratch).expect("removes the pictures");
    assert!(
        same.expect("Chrome draws the page"),
        "Chrome draws {SCROLLED} the same way twice, so its reference holds"
    );
}

#[test]
fn recipes_every_label_is_paired_with_the_field_it_names() {
    for (id, _, html) in recipes().expect("discovers the fixtures") {
        for label in start_tags(&html, "label") {
            let target = label
                .get("for")
                .unwrap_or_else(|| panic!("{id}: a label names its field"));
            assert!(
                ["input", "textarea"]
                    .into_iter()
                    .flat_map(|tag| start_tags(&html, tag))
                    .filter_map(|field| field.get("id").cloned())
                    .any(|field_id| field_id == *target),
                "{id}: the field {target:?} is there"
            );
        }
    }
}

#[test]
fn recipes_every_button_says_what_it_is() {
    for (id, _, html) in recipes().expect("discovers the fixtures") {
        for button in start_tags(&html, "button") {
            let kind = button
                .get("type")
                .unwrap_or_else(|| panic!("{id}: a button says its type"));
            assert_eq!(kind, "button", "{id}: a button in a form is not a submit");
        }
    }
}

#[test]
fn recipes_the_icon_only_trigger_has_an_accessible_name() {
    for (id, _, html) in recipes().expect("discovers the fixtures") {
        for button in start_tags(&html, "button") {
            if !button.contains_key("popovertarget") {
                continue;
            }
            let name = button
                .get("aria-label")
                .cloned()
                .unwrap_or_else(|| panic!("{id}: the trigger is named"));
            assert!(!name.is_empty(), "{id}: the name says something");
        }
    }
}
