//! The harness itself: a trivial fixture passes, a broken one fails, a display list renders
//! through the paint backend alone, and the same fixture renders the same way twice.

#![cfg(any(target_os = "macos", target_os = "linux"))]

use std::path::Path;

use sparklemotion_conformance::compare::compare;
use sparklemotion_conformance::fixture::{paint_fixture, reference_png, wpt_fixture};
use sparklemotion_conformance::fixtures_dir;
use sparklemotion_conformance::paint::PaintScene;
use sparklemotion_conformance::render::{Renderer, Route};
use sparklemotion_conformance::run::{Settings, Verdict, run};

fn settings(root: &Path) -> Settings {
    Settings {
        root: root.to_path_buf(),
        diffs: None,
        bless_paint: false,
    }
}

#[test]
fn a_trivial_fixture_passes_and_a_broken_one_fails() -> anyhow::Result<()> {
    let root = fixtures_dir();
    let mut renderer = Renderer::new()?;
    let trivial = wpt_fixture(&root, &root.join("selftest/trivial.html"))?;
    let outcome = run(&mut renderer, &trivial, &settings(&root));
    assert_eq!(outcome.verdict, Verdict::Pass, "{outcome:?}");
    let broken = wpt_fixture(&root, &root.join("selftest/broken.html"))?;
    let outcome = run(&mut renderer, &broken, &settings(&root));
    assert_eq!(
        outcome.verdict,
        Verdict::Fail("100 pixels differ, by up to 255".into()),
        "one 100px row of green over white"
    );
    Ok(())
}

#[test]
fn a_display_list_renders_alone_and_a_changed_fill_colour_fails() -> anyhow::Result<()> {
    let root = fixtures_dir();
    let mut renderer = Renderer::new()?;
    let fills = paint_fixture(&root, &root.join("paint/fills.json"))?;

    // The same scene with its first solid fill turned from red to blue, next to a copy of the
    // reference image.
    let scratch =
        std::env::temp_dir().join(format!("sparklemotion-mutated-{}", std::process::id()));
    std::fs::create_dir_all(&scratch)?;
    let mut scene: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("paint/fills.json"))?)?;
    let solid = find_solid(&mut scene).expect("fills.json has a solid fill");
    *solid = serde_json::json!({ "r": 0.0, "g": 0.0, "b": 1.0, "a": 1.0, "space": solid["space"] });
    let mutated = scratch.join("fills.json");
    std::fs::write(&mutated, serde_json::to_string(&scene)?)?;
    std::fs::copy(
        reference_png(&root.join("paint/fills.json")),
        reference_png(&mutated),
    )?;
    let changed = paint_fixture(&root, &mutated)?;

    // The two scenes are rendered by this machine, so what they say does not depend on how
    // this machine's renderer rounds the same pixels as the machine the reference image was
    // blessed on. The colour is what differs.
    let before = PaintScene::read(&root.join("paint/fills.json"))?;
    let resources = before.resources(&root)?;
    let first = renderer.list(before.list, resources.clone(), fills.size, Route::Raster)?;
    let after = PaintScene::read(&mutated)?;
    let second = renderer.list(after.list, resources, fills.size, Route::Raster)?;
    let difference = compare(&second, &first, 0)?;
    assert!(
        difference.max_difference > 100,
        "the changed colour shows: {difference:?}"
    );

    // And the comparison with the reference catches it.
    let outcome = run(&mut renderer, &changed, &settings(&root));
    std::fs::remove_dir_all(&scratch)?;
    assert!(
        matches!(outcome.verdict, Verdict::Fail(_)),
        "a changed colour must fail: {outcome:?}"
    );
    Ok(())
}

/// The colour of the first `Solid` fill in a serialised display list.
fn find_solid(value: &mut serde_json::Value) -> Option<&mut serde_json::Value> {
    match value {
        serde_json::Value::Object(map) => {
            if map.contains_key("Solid") {
                return map.get_mut("Solid");
            }
            map.values_mut().find_map(find_solid)
        }
        serde_json::Value::Array(items) => items.iter_mut().find_map(find_solid),
        _ => None,
    }
}

#[test]
fn rendering_is_the_same_run_to_run() -> anyhow::Result<()> {
    let root = fixtures_dir();
    sparklemotion_conformance::fonts::require(&root)?;
    let mut renderer = Renderer::new()?;
    let page = root.join("chrome/effects/text.html");
    let first = renderer.html(&page, &root, (400, 300))?;
    let second = renderer.html(&page, &root, (400, 300))?;
    assert!(first == second, "two renders of one page differ");
    let mut other = Renderer::new()?;
    assert!(
        other.html(&page, &root, (400, 300))? == first,
        "a second app renders the page differently"
    );
    Ok(())
}
