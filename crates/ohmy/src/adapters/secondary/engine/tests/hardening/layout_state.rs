//! Geometry queries after the tree changed and before a resolve. Blitz panics when asked for the
//! box of a node whose layout it dropped, and the panic poisons the document, so the engine
//! refuses the query with a typed error and leaves the document alone.

use crate::adapters::secondary::engine::{EngineDocument, EngineError, EngineOptions};
use crate::domain::geometry::{Point, Px};

fn page() -> EngineDocument {
    let mut doc = EngineDocument::from_html(
        "<div id=a><span id=c>a</span><span id=b>b</span></div>",
        EngineOptions::default(),
    )
    .expect("parses");
    doc.resolve(0.0).expect("resolves");
    doc
}

fn needs_resolve(result: Result<impl std::fmt::Debug, EngineError>, operation: &str) {
    match result {
        Err(EngineError::NeedsResolve { operation: got }) => assert_eq!(got, operation),
        other => panic!("expected NeedsResolve for {operation}, got {other:?}"),
    }
}

#[test]
fn hardening_layout_rect_of_a_sibling_after_remove_is_refused_and_does_not_poison() {
    let mut doc = page();
    let b = doc.element_by_id("b").expect("b");
    let c = doc.element_by_id("c").expect("c");
    doc.remove(c).expect("removes");
    needs_resolve(doc.rect_of(b), "rect_of");
    needs_resolve(doc.layout_snapshot(), "layout_snapshot");
    needs_resolve(
        doc.node_at_point(Point::new(Px(1.0), Px(1.0))),
        "node_at_point",
    );
    assert!(!doc.is_poisoned());
    doc.resolve(0.1).expect("resolves");
    assert!(doc.rect_of(b).expect("box").size.width.0 > 0.0);
    assert!(doc.layout_snapshot().is_ok());
    assert!(!doc.is_poisoned());
}

#[test]
fn hardening_layout_every_change_to_the_tree_marks_layout_stale() {
    let mut doc = page();
    let a = doc.element_by_id("a").expect("a");
    let b = doc.element_by_id("b").expect("b");
    doc.append_element(a, "i").expect("appends");
    needs_resolve(doc.rect_of(a), "rect_of");
    doc.resolve(0.1).expect("resolves");
    doc.append_text(a, "t").expect("appends");
    needs_resolve(doc.rect_of(a), "rect_of");
    doc.flush_styles(0.2).expect("flushes");
    assert!(doc.rect_of(a).is_ok());
    doc.set_text(b, "other").expect("sets");
    needs_resolve(doc.rect_of(b), "rect_of");
    doc.resolve(0.3).expect("resolves");
    assert!(doc.rect_of(b).is_ok());
}

#[test]
fn hardening_layout_changes_that_keep_the_tree_do_not_need_a_resolve() {
    let mut doc = page();
    let b = doc.element_by_id("b").expect("b");
    doc.add_class(b, "x").expect("class");
    doc.set_style_property(b, "color", "red").expect("style");
    assert!(doc.rect_of(b).is_ok());
}

#[test]
fn hardening_layout_a_fresh_document_answers_with_empty_boxes() {
    let doc = EngineDocument::from_html("<p id=a>x</p>", EngineOptions::default()).expect("parses");
    let a = doc.element_by_id("a").expect("a");
    assert!(doc.rect_of(a).is_ok());
}
