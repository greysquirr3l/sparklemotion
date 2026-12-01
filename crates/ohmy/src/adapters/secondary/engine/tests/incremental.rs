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

#[test]
fn a_small_mutation_resolves_faster_than_a_full_rebuild() {
    let html = big_page();
    let started = Instant::now();
    let mut doc = build(&html);
    let full = started.elapsed();

    let cell = by_id(&doc, "c700");
    let mut fastest = full;
    for step in 1..=5_u32 {
        let at = f64::from(step);
        let started = Instant::now();
        doc.toggle_class(cell, "on", None).expect("toggles");
        doc.resolve(at).expect("resolve");
        fastest = fastest.min(started.elapsed());
    }
    assert!(
        fastest * 3 < full,
        "incremental resolve {fastest:?} is not clearly cheaper than a full build {full:?}"
    );
}
