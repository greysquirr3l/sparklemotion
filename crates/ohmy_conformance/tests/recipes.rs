//! The recipe fixtures: the guides' pages, the states they are compared in, and the
//! accessibility checklist the guides carry.

use anyhow::bail;
use ohmy_conformance::fixture::{Kind, discover, start_tags};
use ohmy_conformance::fixtures_dir;
use ohmy_conformance::recipe::State;

/// The recipes the three guides are copied into.
const GUIDES: [&str; 3] = [
    "recipes/collapsing-header.html",
    "recipes/floating-label-input.html",
    "recipes/split-button.html",
];

/// The fixtures of the recipes area, by id, with their state and their markup.
fn recipes() -> anyhow::Result<Vec<(String, State, String)>> {
    discover(&fixtures_dir())?
        .into_iter()
        .filter(|fixture| fixture.area == "recipes")
        .map(|fixture| -> anyhow::Result<_> {
            let Kind::Recipe { state, .. } = &fixture.kind else {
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
            [ohmy_conformance::recipe::Step::Scroll { offset, .. }] => Some(*offset),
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
        let png = ohmy_conformance::fixture::reference_png(&fixtures_dir().join(&id));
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
