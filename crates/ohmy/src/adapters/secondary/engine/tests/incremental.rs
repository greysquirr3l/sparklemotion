//! Re-resolving after a small edit costs less than building the document again.

use std::fmt::Write as _;
use std::time::Instant;

use super::support::by_id;
use crate::adapters::secondary::engine::{EngineDocument, EngineOptions};

fn big_page() -> String {
    let mut rows = String::new();
    for i in 0..1500 {
        write!(
            rows,
            "<div class=row><span class=cell id=c{i}>cell {i}</span><b>x</b></div>"
        )
        .expect("writing to a String");
    }
    format!("<body>{rows}</body>")
}

const CSS: &str = ".row{display:flex;gap:4px;padding:2px}.cell{flex:1}.cell.on{color:red}";

fn build(html: &str) -> EngineDocument {
    let mut doc = EngineDocument::from_html(html, EngineOptions::default()).expect("parses");
    doc.add_stylesheet(CSS).expect("adds");
    doc.resolve(0.0).expect("resolve");
    doc
}

// Observed ratio is about 30 in debug and 70 in release on macOS and above 10 on Windows, but
// about 9 in a Linux container; 5 survives a loaded machine and any platform and still fails if
// the edit costs a full rebuild.
const MARGIN: u32 = 5;

fn median(mut runs: Vec<std::time::Duration>) -> std::time::Duration {
    runs.sort();
    runs.get(runs.len() / 2).copied().unwrap_or_default()
}

#[test]
fn a_small_mutation_resolves_faster_than_a_full_rebuild() {
    // Medians of equal run counts: the best of a few runs on each side passes by luck even when
    // the two cost the same. A full build lays out 1 500 rows; the edit restyles one cell.
    const RUNS: u32 = 7;
    let html = big_page();
    let mut doc = build(&html);
    let cell = by_id(&doc, "c700");
    let mut full_runs = Vec::new();
    let mut incremental_runs = Vec::new();
    for step in 0..RUNS {
        // The two measurements share a phase. A machine that gets busy in the middle of a run
        // slows both down, so the ratio they measure holds; measured in separate phases, a
        // busy moment lands on one of them and fails a test that is about the algorithm.
        let started = Instant::now();
        let full = build(&html);
        full_runs.push(started.elapsed());
        drop(full);

        let at = f64::from(step) + 1.0;
        let started = Instant::now();
        doc.toggle_class(cell, "on", None).expect("toggles");
        doc.resolve(at).expect("resolve");
        incremental_runs.push(started.elapsed());
    }
    let full = median(full_runs);
    let incremental = median(incremental_runs);
    eprintln!("incremental {incremental:?}, full {full:?}");
    assert!(
        incremental * MARGIN < full,
        "incremental resolve {incremental:?} is not {MARGIN} times cheaper than a full build {full:?}"
    );
}
