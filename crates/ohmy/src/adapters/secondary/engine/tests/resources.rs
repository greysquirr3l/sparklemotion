//! Resource loading through the caller's loader, and the limits seam.

use super::support::{by_id, rect};
use crate::adapters::secondary::engine::{
    EmbeddedLoader, EngineDocument, EngineError, EngineOptions, Limits, LoadError,
};

const SHEET: &[u8] = b"#a{height:77px}";

fn options() -> EngineOptions {
    EngineOptions::default()
        .with_base_url("embedded://app/index.html")
        .with_loader(EmbeddedLoader::new([("/app.css", SHEET)]))
}

#[test]
fn linked_stylesheets_load_through_the_caller_supplied_loader() {
    let html = "<head><link rel=stylesheet href=app.css></head><body><div id=a></div></body>";
    let mut doc = EngineDocument::from_html(html, options()).expect("parses");
    doc.resolve(0.0);
    assert_eq!(rect(&doc, "a").size.height.0, 77.0);
    assert_eq!(doc.take_resource_errors(), Vec::new());
}

#[test]
fn a_missing_resource_is_recorded_with_its_url_and_does_not_block_layout() {
    let html = "<head><link rel=stylesheet href=gone.css></head><body><div id=a style='height:5px'></div></body>";
    let mut doc = EngineDocument::from_html(html, options()).expect("parses");
    doc.resolve(0.0);
    assert_eq!(rect(&doc, "a").size.height.0, 5.0);
    let errors = doc.take_resource_errors();
    assert!(
        matches!(errors.as_slice(), [LoadError::NotFound { url }] if url.ends_with("/gone.css")),
        "{errors:?}"
    );
    assert!(
        doc.take_resource_errors().is_empty(),
        "errors are taken once"
    );
}

#[test]
fn network_urls_are_refused_and_no_loader_means_no_loading() {
    let html = "<head><link rel=stylesheet href='https://example.com/a.css'></head><body><div id=a></div></body>";
    let mut doc = EngineDocument::from_html(html, options()).expect("parses");
    doc.resolve(0.0);
    assert!(matches!(
        doc.take_resource_errors().as_slice(),
        [LoadError::NetworkDisabled { .. }]
    ));
    let mut bare = EngineDocument::from_html(html, EngineOptions::default()).expect("parses");
    bare.resolve(0.0);
    assert_eq!(
        by_id(&bare, "a"),
        bare.query_selector("#a").expect("parses").expect("found")
    );
    assert!(bare.take_resource_errors().iter().all(|e| matches!(
        e,
        LoadError::NetworkDisabled { .. } | LoadError::NoLoader { .. }
    )));
}

#[test]
fn the_base_url_must_be_absolute() {
    let err = EngineDocument::from_html("<p>", EngineOptions::default().with_base_url("not a url"));
    assert!(matches!(err, Err(EngineError::InvalidBaseUrl { url }) if url == "not a url"));
}

#[test]
fn text_and_resource_limits_are_enforced() {
    let limits = Limits::default()
        .with_max_text_bytes(16)
        .with_max_resource_bytes(4);
    let big = EngineDocument::from_html(
        &"x".repeat(17),
        EngineOptions::default().with_limits(limits),
    );
    assert!(matches!(
        big,
        Err(EngineError::TooLarge {
            what: "html",
            size: 17,
            limit: 16
        })
    ));
    let mut doc = EngineDocument::from_html("<p>", EngineOptions::default().with_limits(limits))
        .expect("parses");
    assert!(matches!(
        doc.add_stylesheet(&"a".repeat(40)),
        Err(EngineError::TooLarge { .. })
    ));
    let html = "<head><link rel=stylesheet href=app.css></head>";
    let opts = options().with_limits(Limits::default().with_max_resource_bytes(4));
    let mut doc = EngineDocument::from_html(html, opts).expect("parses");
    doc.resolve(0.0);
    assert!(matches!(
        doc.take_resource_errors().as_slice(),
        [LoadError::TooLarge { .. }]
    ));
}
