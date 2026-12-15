//! Sweeps CSS and table values that used to reach an abort inside the engine, and reports
//! which ones still do. Run it with
//! `cargo run -p sparklemotion --example probe_sweep --features document --release`.
//!
//! A case that prints `PANIC` reached a panic that was not stopped at its source. A case
//! that prints `no panic` was stopped before the engine saw it, either by a limit or by a
//! rewrite. A case that prints `LIMIT` was refused.

use sparklemotion::adapters::secondary::engine::{EngineDocument, EngineOptions};

/// Loads and resolves a document. A panic that escapes is caught by the engine's guard and
/// reported as an error, so the message tells us whether the engine stopped it.
fn probe(html: &str) -> &'static str {
    let mut doc = match EngineDocument::from_html(html, EngineOptions::default()) {
        Ok(doc) => doc,
        Err(sparklemotion::adapters::secondary::engine::EngineError::LimitExceeded {
            limit: _,
            observed: _,
            max: _,
        }) => return "LIMIT",
        Err(_) => return "error",
    };
    match doc.resolve(0.0) {
        Ok(()) => "ok",
        Err(e) => {
            let text = e.to_string();
            if text.contains("panicked") {
                "PANIC"
            } else {
                "error"
            }
        }
    }
}

/// Sweeps one property over a list of values.
fn sweep(property: &str, values: &[&str]) {
    let mut bad = Vec::new();
    for value in values {
        let html = format!("<p style='{property}:{value}'>text</p>");
        if probe(&html) == "PANIC" {
            bad.push(*value);
        }
    }
    if bad.is_empty() {
        println!("{property}: no panic");
    } else {
        println!("{property}: PANIC at {bad:?}");
    }
}

fn main() {
    // A row with more cells than the column counter can hold.
    let many_cells = "<table><tr>".to_owned() + &"<td>".repeat(70_000);
    let cells = probe(&many_cells);
    println!("70 000 cells in one row: {cells}");

    // A length too large for float layout, through each path a CSS value can take. The
    // sheets are built from parts so that the braces in a rule are not read as a format
    // argument.
    let sheet = |rule: &str| {
        let mut html = String::from("<style>");
        html.push_str(rule);
        html.push_str("</style><p>text</p>");
        probe(&html)
    };
    let block = sheet("p{padding:1e39px}");
    println!("padding via style block: {block}");
    let inline = probe("<p style='padding:1e39px'>text</p>");
    println!("padding via inline style: {inline}");
    let class = sheet(".x{padding:1e39px}");
    println!("padding via a class rule: {class}");

    let huge = ["1e39", "3.4e38", "1e400"];
    sweep("colspan", &huge);
    sweep("rowspan", &huge);
    sweep("font-size", &huge);
    sweep("line-height", &huge);
    sweep("padding", &huge);
    sweep("zoom", &huge);
    sweep("width", &huge);
    sweep("border", &huge);
    sweep("transform", &huge);
    sweep("columns", &huge);
    println!("done");
}
