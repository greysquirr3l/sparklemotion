//! The mutation API's own limits: a caller that keeps appending must not grow the tree
//! past the node and depth limits the pre-parse scan enforces.

use super::support::page;
use crate::adapters::secondary::engine::{
    EngineDocument, EngineError, EngineOptions, LimitKind, Limits,
};
use crate::domain::ids::NodeId;

fn with_limits(limits: Limits) -> EngineDocument {
    let mut doc = EngineDocument::from_html(
        "<body><div id=root></div></body>",
        EngineOptions::default().with_limits(limits),
    )
    .expect("parses");
    doc.resolve(0.0).expect("resolve");
    doc
}

#[test]
fn appending_past_the_node_limit_is_refused() {
    let limits = Limits::default().with_limit(LimitKind::NodeCount, 20);
    let mut doc = with_limits(limits);
    let root = doc.element_by_id("root").expect("element exists");
    let mut last = root;
    for _ in 0..64 {
        match doc.append_element(last, "div") {
            Ok(node) => last = node,
            Err(EngineError::LimitExceeded { limit, .. }) => {
                assert_eq!(limit, LimitKind::NodeCount);
                return;
            }
            Err(other) => panic!("unexpected error: {other}"),
        }
    }
    panic!("the node limit was never reached");
}

#[test]
fn appending_past_the_depth_limit_is_refused() {
    let limits = Limits::default().with_limit(LimitKind::DomDepth, 10);
    let mut doc = with_limits(limits);
    let root = doc.element_by_id("root").expect("element exists");
    let mut last = root;
    for _ in 0..64 {
        match doc.append_element(last, "div") {
            Ok(node) => last = node,
            Err(EngineError::LimitExceeded { limit, .. }) => {
                assert_eq!(limit, LimitKind::DomDepth);
                return;
            }
            Err(other) => panic!("unexpected error: {other}"),
        }
    }
    panic!("the depth limit was never reached");
}

#[test]
fn appending_text_past_the_node_limit_is_refused() {
    let limits = Limits::default().with_limit(LimitKind::NodeCount, 20);
    let mut doc = with_limits(limits);
    let root = doc.element_by_id("root").expect("element exists");
    for _ in 0..64 {
        match doc.append_text(root, "x") {
            Ok(_) => {}
            Err(EngineError::LimitExceeded { limit, .. }) => {
                assert_eq!(limit, LimitKind::NodeCount);
                return;
            }
            Err(other) => panic!("unexpected error: {other}"),
        }
    }
    panic!("the node limit was never reached");
}

#[test]
fn text_set_under_a_style_element_is_scanned_as_css() {
    let mut doc = page("<body><style id=s></style></body>");
    let style = doc.element_by_id("s").expect("element exists");
    // A sheet whose selector has more descendant combinators than the limit allows is
    // refused.
    let long_selector = format!("{}a{{color:red}}", "a ".repeat(600));
    let err = doc
        .set_text(style, &long_selector)
        .expect_err("the selector is too complex");
    assert!(
        matches!(err, EngineError::LimitExceeded { .. }),
        "unexpected error: {err}"
    );
}

#[test]
fn text_set_under_a_style_element_cuts_out_an_unusable_import() {
    let mut doc = page("<body><style id=s></style></body>");
    let style = doc.element_by_id("s").expect("element exists");
    doc.set_text(style, "@import url('http://[');a{color:red}")
        .expect("the rest of the sheet is fine");
    let errors = doc.take_resource_errors();
    assert!(
        !errors.is_empty(),
        "the unusable import is reported: {errors:?}"
    );
}

#[test]
fn an_empty_import_under_a_style_element_does_not_panic() {
    let mut doc = page("<body><style id=s></style></body>");
    let style = doc.element_by_id("s").expect("element exists");
    doc.set_text(style, "@import ;a{color:red}")
        .expect("an import with no target is dropped");
    doc.resolve(0.0).expect("the document still resolves");
}

#[test]
fn text_set_under_a_plain_element_is_not_treated_as_css() {
    let mut doc = page("<body><div id=d></div></body>");
    let div = doc.element_by_id("d").expect("element exists");
    // A long run of selectors is fine as text; only a `<style>` element's text is CSS.
    let text = format!("{}a{{color:red}}", "a".repeat(600));
    doc.set_text(div, &text).expect("text is not CSS");
    assert_eq!(
        doc.attribute(div, "id").expect("reads"),
        Some("d".to_owned())
    );
}

#[test]
fn set_text_refuses_a_node_that_does_not_exist() {
    let mut doc = page("<body></body>");
    let err = doc.set_text(NodeId(9999), "x").expect_err("no such node");
    assert!(matches!(err, EngineError::NodeNotFound(_)), "{err}");
}
