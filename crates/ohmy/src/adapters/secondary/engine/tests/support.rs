//! Shared helpers for the engine tests.

use crate::adapters::secondary::engine::{EngineDocument, EngineOptions};
use crate::domain::geometry::Rect;
use crate::domain::ids::NodeId;

/// Parses and resolves a page at the default 800 by 600 viewport.
pub(super) fn page(html: &str) -> EngineDocument {
    let mut doc = EngineDocument::from_html(html, EngineOptions::default()).expect("parses");
    doc.resolve(0.0).expect("resolve");
    doc
}

/// A page with a stylesheet, resolved.
pub(super) fn styled(html: &str, css: &str) -> EngineDocument {
    let mut doc = EngineDocument::from_html(html, EngineOptions::default()).expect("parses");
    doc.add_stylesheet(css).expect("adds");
    doc.resolve(0.0).expect("resolve");
    doc
}

pub(super) fn by_id(doc: &EngineDocument, id: &str) -> NodeId {
    doc.element_by_id(id).expect("element exists")
}

pub(super) fn rect(doc: &EngineDocument, id: &str) -> Rect {
    doc.rect_of(by_id(doc, id)).expect("has a box")
}

/// `(x, y, width, height)` as plain numbers, for readable assertions.
pub(super) fn xywh(r: Rect) -> (f32, f32, f32, f32) {
    (r.origin.x.0, r.origin.y.0, r.size.width.0, r.size.height.0)
}
