//! Helpers shared by the display list tests.

use crate::adapters::secondary::engine::{EngineDocument, EngineOptions};
use crate::domain::build_report::DisplayListBuild;
use crate::domain::item::DisplayItem;

/// Builds the display list of a page with a stylesheet at the default 800 by 600 viewport.
pub(super) fn build(html: &str, css: &str) -> DisplayListBuild {
    let mut doc = EngineDocument::from_html(html, EngineOptions::default()).expect("parses");
    if !css.is_empty() {
        doc.add_stylesheet(css).expect("adds");
    }
    doc.resolve(0.0).expect("resolves");
    doc.build_display_list().expect("builds")
}

/// The items of a build.
pub(super) fn items(build: &DisplayListBuild) -> &[DisplayItem] {
    build.list.items()
}
