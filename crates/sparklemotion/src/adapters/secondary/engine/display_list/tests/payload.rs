//! The payload bound: the display list cannot grow past what its limits allow, however much one
//! item carries. These tests count units and list entries; none of them measures time or memory.
//!
//! `payload_probe_*` are manual probes for the amplification case found in review (a 720 KB
//! stylesheet with a 60 000 layer `text-shadow` or `box-shadow` on thousands of elements). They
//! are ignored by default because they take seconds in a debug build. Run one in release mode and
//! read peak memory with `/usr/bin/time -l` on macOS:
//!
//! ```text
//! cargo test --release -p sparklemotion --features document,serde -- --ignored --nocapture payload_probe
//! ```

use std::sync::Arc;

use crate::adapters::secondary::engine::{
    EngineDocument, EngineError, EngineOptions, LimitKind, Limits,
};
use crate::domain::build_report::{DiagnosticKind, DisplayListBuild};
use crate::domain::fill::Fill;
use crate::domain::item::DisplayItem;

fn try_build(html: &str, css: &str, limits: Limits) -> Result<DisplayListBuild, EngineError> {
    let mut doc = EngineDocument::from_html(html, EngineOptions::default().with_limits(limits))
        .expect("parses");
    doc.add_stylesheet(css).expect("adds");
    doc.resolve(0.0).expect("resolves");
    doc.build_display_list()
}

fn divs(n: usize, text: &str) -> String {
    format!(
        "<body>{}</body>",
        format!("<div class=s>{text}</div>").repeat(n)
    )
}

fn count(build: &DisplayListBuild, kind: DiagnosticKind) -> Option<usize> {
    build
        .diagnostics
        .iter()
        .find(|d| d.kind == kind)
        .map(|d| d.count)
}

#[test]
fn a_text_shadow_list_is_cut_to_64_layers_and_reported_once_per_kind() {
    let list = vec!["1px 1px red"; 300].join(",");
    let b = try_build(
        &divs(3, "word"),
        &format!("html,body{{margin:0}}.s{{text-shadow:{list}}}"),
        Limits::default(),
    )
    .expect("builds");
    let runs: Vec<_> = b
        .list
        .items()
        .iter()
        .filter_map(|i| match i {
            DisplayItem::GlyphRun(r) => Some(r),
            _ => None,
        })
        .collect();
    assert!(runs.len() >= 3, "one run per element at least");
    assert!(runs.iter().all(|r| r.shadows.len() == 64));
    assert_eq!(count(&b, DiagnosticKind::ListTruncated), Some(3));
}

#[test]
fn the_runs_of_one_element_share_one_shadow_list() {
    let b = try_build(
        "<body><p class=s>one two three four five six seven eight nine ten</p></body>",
        "html,body{margin:0}.s{width:60px;font-size:20px;text-shadow:1px 1px red,2px 2px blue}",
        Limits::default(),
    )
    .expect("builds");
    let runs: Vec<_> = b
        .list
        .items()
        .iter()
        .filter_map(|i| match i {
            DisplayItem::GlyphRun(r) => Some(r),
            _ => None,
        })
        .collect();
    assert!(runs.len() > 1, "the paragraph wraps into several runs");
    assert!(
        runs.windows(2)
            .all(|w| Arc::ptr_eq(&w[0].shadows, &w[1].shadows)),
        "one allocation, not one copy per run"
    );
}

#[test]
fn the_tiles_of_a_gradient_layer_share_one_stop_list() {
    let b = try_build(
        "<body><div class=s></div></body>",
        "html,body{margin:0}.s{width:40px;height:10px;\
         background:linear-gradient(red,green,blue) 0 0/10px 10px repeat}",
        Limits::default(),
    )
    .expect("builds");
    let stops: Vec<*const crate::domain::fill::ColorStop> = b
        .list
        .items()
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Fill(f) => match &f.fill {
                Fill::Linear(g) => Some(g.stops.as_slice().as_ptr()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(stops.len(), 4);
    assert!(stops.iter().all(|p| *p == stops[0]));
}

#[test]
fn box_shadow_layers_and_background_layers_stop_at_64() {
    let shadows = vec!["0 0 1px red"; 200].join(",");
    let layers = vec!["linear-gradient(red,blue)"; 200].join(",");
    let b = try_build(
        "<body><div class=s></div></body>",
        &format!(
            "html,body{{margin:0}}.s{{width:20px;height:20px;box-shadow:{shadows};background:{layers}}}"
        ),
        Limits::default(),
    )
    .expect("builds");
    let (mut shadow_layers, mut fills) = (0, 0);
    for item in b.list.items() {
        match item {
            DisplayItem::BoxShadow(s) => shadow_layers += s.layers.len(),
            DisplayItem::Fill(_) => fills += 1,
            _ => {}
        }
    }
    assert_eq!(shadow_layers, 64);
    assert_eq!(fills, 64);
    assert_eq!(count(&b, DiagnosticKind::ListTruncated), Some(2));
}

#[test]
fn a_gradient_with_more_than_256_stops_is_not_painted_and_is_reported() {
    let stops = (0..300)
        .map(|i| format!("#{i:06x}"))
        .collect::<Vec<_>>()
        .join(",");
    let b = try_build(
        "<body><div class=s></div></body>",
        &format!(
            "html,body{{margin:0}}.s{{width:20px;height:20px;background:linear-gradient({stops})}}"
        ),
        Limits::default(),
    )
    .expect("builds");
    assert!(
        !b.list
            .items()
            .iter()
            .any(|i| matches!(i, DisplayItem::Fill(_)))
    );
    assert_eq!(count(&b, DiagnosticKind::ListTruncated), Some(1));
}

#[test]
fn payload_over_the_limit_is_a_typed_refusal_that_stops_early() {
    let shadows = vec!["0 0 1px red"; 64].join(",");
    let css = format!("html,body{{margin:0}}.s{{width:5px;height:5px;box-shadow:{shadows}}}");
    let html = divs(100, "");
    // 100 boxes with 64 shadow layers each is 6 400 layers plus the items.
    let tight = Limits::default().with_limit(LimitKind::DisplayPayload, 1_000);
    let Err(EngineError::LimitExceeded {
        limit,
        observed,
        max,
    }) = try_build(&html, &css, tight)
    else {
        panic!("the payload limit must refuse this document");
    };
    assert_eq!(limit, LimitKind::DisplayPayload);
    assert_eq!(max, 1_000);
    // The walk stops at the first crossing, so the observed total is at most one layer list
    // past the cap and not the 6 400 the document asks for.
    assert!(
        observed > 1_000 && observed <= 1_000 + 64,
        "observed {observed}"
    );
    let roomy = Limits::default().with_limit(LimitKind::DisplayPayload, 7_000);
    assert!(try_build(&html, &css, roomy).is_ok());
    let exact = Limits::default().with_limit(LimitKind::DisplayItems, 100);
    assert!(
        matches!(
            try_build(&html, &css, exact),
            Err(EngineError::LimitExceeded {
                limit: LimitKind::DisplayItems,
                observed: _,
                max: _
            })
        ),
        "the item limit still counts items"
    );
}

#[test]
fn glyphs_count_toward_the_payload() {
    let text = "x".repeat(500);
    let html = format!("<body><p class=s>{text}</p></body>");
    let css = "html,body{margin:0}.s{width:100px;font-size:10px;word-break:break-all}";
    let tight = Limits::default().with_limit(LimitKind::DisplayPayload, 100);
    assert!(matches!(
        try_build(&html, css, tight),
        Err(EngineError::LimitExceeded {
            limit: LimitKind::DisplayPayload,
            observed: _,
            max: _
        })
    ));
    assert!(try_build(&html, css, Limits::default()).is_ok());
}

/// The review's text-shadow amplification: a 60 000 layer list on thousands of elements.
fn probe(kind: &str, layers: usize, elements: usize) {
    let (item, property) = match kind {
        "text" => ("1px 1px red", "text-shadow"),
        _ => ("0 0 1px red", "box-shadow"),
    };
    let list = vec![item; layers].join(",");
    let css = format!(".s{{{property}:{list}}}");
    let html = divs(elements, "w");
    let started = std::time::Instant::now();
    let result = try_build(&html, &css, Limits::default());
    let shown = match &result {
        Ok(b) => format!("built {} items", b.list.items().len()),
        Err(e) => format!("refused: {e}"),
    };
    println!(
        "{kind}: {layers} layers x {elements} elements, css {} bytes: {shown} in {:?}",
        css.len(),
        started.elapsed()
    );
}

#[test]
#[ignore = "manual probe, see the module docs"]
fn payload_probe_text_shadow_60000_layers_on_9000_elements() {
    probe("text", 60_000, 9_000);
}

#[test]
#[ignore = "manual probe, see the module docs"]
fn payload_probe_box_shadow_60000_layers_on_3000_elements() {
    probe("box", 60_000, 3_000);
}
