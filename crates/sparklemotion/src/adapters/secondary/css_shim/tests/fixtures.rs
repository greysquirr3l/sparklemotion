//! Real stylesheets through the shim: the guide recreations in `tests/golden`, and any pages in
//! `SPARKLEMOTION_FIXTURE_DIR` (the `pattern_lab` pages live outside the repository):
//!
//! ```text
//! SPARKLEMOTION_FIXTURE_DIR=<dir> cargo test -p sparklemotion --features document --lib shim_fixture -- --nocapture
//! ```
//!
//! These pages need only selector and property rewrites, both of which can be undone exactly,
//! so undoing them must give back the stylesheet byte for byte: the shim changed nothing else.

use std::path::Path;

use super::super::properties::DROPPED;
use super::super::{ShimEnvironment, ShimLimits, shim_stylesheet};
use crate::adapters::secondary::engine::{EngineDocument, EngineOptions};

const MIRRORED: [&str; 7] = [
    "focus-within",
    "focus-visible",
    "placeholder-shown",
    "user-valid",
    "user-invalid",
    "popover-open",
    "open",
];

/// The text of every `<style>` element, found by plain text search.
fn style_blocks(html: &str) -> Vec<&str> {
    let mut blocks = Vec::new();
    let mut rest = html;
    while let Some(open) = rest.find("<style") {
        let after = rest.get(open..).unwrap_or_default();
        let Some(start) = after.find('>') else { break };
        let body = after.get(start + 1..).unwrap_or_default();
        let Some(end) = body.find("</style>") else {
            break;
        };
        blocks.push(body.get(..end).unwrap_or_default());
        rest = body.get(end..).unwrap_or_default();
    }
    blocks
}

/// Undoes the selector and property rewrites, and the zero duration added after a
/// scroll-driven `animation-timeline`.
fn undo(css: &str) -> String {
    let mut out = css.to_owned();
    for pseudo in MIRRORED {
        out = out.replace(
            &format!("[data-sparklemotion-{pseudo}]"),
            &format!(":{pseudo}"),
        );
    }
    out.replace("--sparklemotion-", "")
        .replace(";animation-duration:0s", "")
}

/// Shims every stylesheet of `html` and checks it. Returns the number of rewrites.
fn check_page(name: &str, html: &str) -> usize {
    let mut rewrites = 0;
    for css in style_blocks(html) {
        let out = shim_stylesheet(css, ShimEnvironment::default(), &ShimLimits::default())
            .expect("within limits");
        assert!(out.diagnostics.is_empty(), "{name}: {:?}", out.diagnostics);
        if out.rewrites == 0 {
            assert_eq!(
                out.css, css,
                "{name}: nothing to rewrite, so nothing may change"
            );
        } else if out.extracted.is_empty() && !out.media_dependent {
            assert_eq!(undo(&out.css), css, "{name}: only the rewrites may differ");
        }
        rewrites += out.rewrites;
    }
    rewrites
}

#[test]
fn shim_fixture_guides_change_only_where_the_shim_rewrites() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let mut seen = Vec::new();
    for entry in std::fs::read_dir(&dir).expect("tests/golden exists") {
        let path = entry.expect("entry").path();
        if path.extension().is_some_and(|e| e == "html") {
            let html = std::fs::read_to_string(&path).expect("reads");
            let name = path.display().to_string();
            seen.push((name.clone(), check_page(&name, &html)));
        }
    }
    let rewrites_of = |file: &str| {
        seen.iter()
            .find(|(name, _)| name.ends_with(file))
            .map_or(0, |(_, n)| *n)
    };
    // `:focus-within` three times and `:placeholder-shown` once.
    assert_eq!(rewrites_of("input_field.html"), 4);
    // `scroll-timeline-name`, `animation-range`, and the zero duration after
    // `animation-timeline`.
    assert_eq!(rewrites_of("collapsing_header.html"), 3);
    assert_eq!(rewrites_of("colours.html"), 0);
}

#[test]
fn shim_fixture_pages_from_the_fixture_dir_change_only_where_the_shim_rewrites() {
    let Ok(dir) = std::env::var("SPARKLEMOTION_FIXTURE_DIR") else {
        return;
    };
    for entry in std::fs::read_dir(&dir).expect("SPARKLEMOTION_FIXTURE_DIR exists") {
        let path = entry.expect("entry").path();
        if path.extension().is_some_and(|e| e == "html") {
            let html = std::fs::read_to_string(&path).expect("reads");
            let name = path.display().to_string();
            let rewrites = check_page(&name, &html);
            println!("{name}: {rewrites} rewrites");
        }
    }
}

/// The shim moves exactly the properties the engine drops: if a Blitz or Stylo upgrade starts
/// parsing one, it must leave the list (and its owner must check the behaviour).
#[test]
fn shim_moves_only_properties_the_engine_rejects() {
    let doc =
        EngineDocument::from_html("<p>", EngineOptions::default().with_raw_css()).expect("parses");
    assert!(
        doc.declaration_is_valid("color", "inherit"),
        "the probe works"
    );
    for dropped in DROPPED {
        assert!(
            !doc.declaration_is_valid(dropped.name, "inherit"),
            "the engine now parses `{}`; take it off the shim's list",
            dropped.name
        );
    }
}
