//! Helpers shared by the display list tests.

use std::collections::HashMap;

use crate::adapters::secondary::engine::{EngineDocument, EngineOptions};
use crate::domain::build_report::DisplayListBuild;
use crate::domain::display_list::DisplayList;
use crate::domain::ids::NodeId;
use crate::domain::item::DisplayItem;

/// A resolved page and its display list.
pub(super) struct Built {
    pub(super) doc: EngineDocument,
    /// The build with its list resolved to the flat form a paint backend walks.
    pub(super) build: DisplayListBuild,
    /// The list as the engine built it, placed in its spatial tree and clip table.
    pub(super) placed: DisplayList,
}

/// Builds the display list of a page with a stylesheet at the default 800 by 600 viewport, in
/// the flat form.
pub(super) fn build(html: &str, css: &str) -> DisplayListBuild {
    built(html, css).build
}

/// Like [`build`], and keeps the document so tests can look nodes up.
pub(super) fn built(html: &str, css: &str) -> Built {
    let mut doc = EngineDocument::from_html(html, EngineOptions::default()).expect("parses");
    if !css.is_empty() {
        doc.add_stylesheet(css).expect("adds");
    }
    doc.resolve(0.0).expect("resolves");
    let mut build = doc.build_display_list().expect("builds");
    let placed = build.list.clone();
    build.list = placed.resolved().into_owned();
    Built { doc, build, placed }
}

impl Built {
    /// The id of an element by its `id` attribute.
    pub(super) fn node(&self, id: &str) -> NodeId {
        self.doc.element_by_id(id).expect("element exists")
    }

    /// Each item as `kind:name`, with `name` the element's `id` attribute (or `?`). Pushes and
    /// pops are `push-sc`, `pop-sc`, `push-clip` and `pop-clip`.
    pub(super) fn tags(&self, names: &[&str]) -> Vec<String> {
        let by_node: HashMap<NodeId, &str> = names.iter().map(|n| (self.node(n), *n)).collect();
        self.build
            .list
            .items()
            .iter()
            .map(|item| {
                let kind = match item {
                    DisplayItem::Fill(_) => "fill",
                    DisplayItem::Border(_) => "border",
                    DisplayItem::BoxShadow(_) => "shadow",
                    DisplayItem::GlyphRun(_) => "text",
                    DisplayItem::Image(_) => "image",
                    DisplayItem::Path(_) => "path",
                    DisplayItem::PushClip(_) => "push-clip",
                    DisplayItem::PopClip(_) => "pop-clip",
                    DisplayItem::PushStackingContext(_) => "push-sc",
                    DisplayItem::PopStackingContext(_) => "pop-sc",
                    DisplayItem::Slot(_) => "slot",
                };
                format!(
                    "{kind}:{}",
                    by_node.get(&item.node()).copied().unwrap_or("?")
                )
            })
            .collect()
    }
}

/// The items of a build.
pub(super) fn items(build: &DisplayListBuild) -> &[DisplayItem] {
    build.list.items()
}

/// `build` with its list resolved to the flat form a paint backend walks.
pub(super) fn flat(mut build: DisplayListBuild) -> DisplayListBuild {
    build.list = build.list.resolved().into_owned();
    build
}
