//! Runs every fixture, checks `docs/conformance.md`, and fails on a regression.
//!
//! With `SPARKLEMOTION_BLESS=1` it rewrites the paint fixtures' reference images, the document, and
//! `expected-passes.txt` from this run instead; read the diff before committing it.

#![cfg(any(target_os = "macos", target_os = "linux"))]

use std::path::PathBuf;

use anyhow::{Context as _, bail};
use sparklemotion_conformance::fixture::discover;
use sparklemotion_conformance::fixtures_dir;
use sparklemotion_conformance::render::Renderer;
use sparklemotion_conformance::report::{markdown, passing_list, regressions};
use sparklemotion_conformance::run::{Outcome, Settings, Verdict, run};

/// Where WPT tests came from, as `import_wpt` recorded it in the manifest.
fn wpt_source(root: &std::path::Path) -> String {
    std::fs::read_to_string(root.join("wpt/MANIFEST"))
        .ok()
        .and_then(|text| {
            text.lines()
                .find_map(|l| l.strip_prefix("# Source: ").map(str::to_owned))
        })
        .unwrap_or_else(|| "none imported".to_owned())
}

#[test]
fn conformance() -> anyhow::Result<()> {
    let bless = std::env::var("SPARKLEMOTION_BLESS").is_ok_and(|v| v == "1");
    let root = fixtures_dir();
    let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let doc_path = crate_dir.join("../../docs/conformance.md");
    let expected_path = crate_dir.join(if cfg!(target_os = "macos") {
        "expected-passes.txt".to_owned()
    } else {
        format!("expected-passes.{}.txt", std::env::consts::OS)
    });
    let diffs = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("conformance");
    if diffs.exists() {
        std::fs::remove_dir_all(&diffs)?;
    }
    let settings = Settings {
        root: root.clone(),
        diffs: Some(diffs.clone()),
        bless_paint: bless,
    };
    // Without the fonts, Ahem tests would pass or fail on fallback fonts.
    sparklemotion_conformance::fonts::require(&root)?;
    let mut renderer = Renderer::new()?;
    let outcomes: Vec<Outcome> = discover(&root)?
        .iter()
        .map(|fixture| run(&mut renderer, fixture, &settings))
        .collect();
    let doc = markdown(&outcomes, &wpt_source(&root))?;
    let passing = passing_list(&outcomes);
    // docs/conformance.md is the macOS report; other platforms keep only their pass list.
    let reports_doc = cfg!(target_os = "macos");
    if bless {
        if reports_doc {
            std::fs::write(&doc_path, &doc)?;
        }
        std::fs::write(&expected_path, &passing)?;
        return Ok(());
    }
    let errors: Vec<&Outcome> = outcomes
        .iter()
        .filter(|o| matches!(o.verdict, Verdict::Error(_)) && o.area == "paint")
        .collect();
    if !errors.is_empty() {
        bail!("paint fixtures could not run: {errors:#?}");
    }
    let expected = std::fs::read_to_string(&expected_path)
        .with_context(|| format!("reading {}", expected_path.display()))?;
    // The paint fixtures are compared with reference images blessed on a machine with a
    // hardware renderer. The CI Linux runner renders with software Vulkan, and its pixels
    // differ from the blessed ones, so there those fixtures are left out of the gate: the
    // engine's own fixtures, which are compared with a page the same renderer drew, still
    // gate, and a renderer that cannot draw at all still fails the run above. The macOS
    // runner keeps the whole gate.
    let gate = if cfg!(target_os = "linux") && std::env::var_os("CI").is_some() {
        expected
            .lines()
            .filter(|id| !id.starts_with("paint/"))
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        expected.clone()
    };
    let lost = regressions(&gate, &outcomes);
    if !lost.is_empty() {
        bail!(
            "{} fixtures that passed before fail now; images are in {}:\n{}",
            lost.len(),
            diffs.display(),
            lost.join("\n")
        );
    }
    let current = std::fs::read_to_string(&doc_path).unwrap_or_default();
    let stale = (reports_doc && current != doc) || expected != passing;
    // The report records exact pixel counts, which move with the machine's macOS, GPU and
    // fonts. CI runs on another machine than the one the report was blessed on, so there only
    // the regression check above is a gate.
    if stale && std::env::var_os("CI").is_some() {
        eprintln!(
            "the checked-in report or pass list differs from this machine's (no fixture that \
             passed fails); bless on a development Mac, not from CI"
        );
        return Ok(());
    }
    if stale {
        bail!(
            "docs/conformance.md or expected-passes.txt is stale (new passes or changed \
             results); run with SPARKLEMOTION_BLESS=1 and review the diff"
        );
    }
    Ok(())
}
