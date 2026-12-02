//! Builds the domain display list from a resolved document.
//!
//! [`EngineDocument::build_display_list`] walks the laid-out tree in CSS 2.1 Appendix E order
//! and emits [`DisplayItem`]s in document CSS pixels, plus the fonts and images they use in a
//! content-deduplicated [`ResourceTable`]. Nothing here paints: the output is the input of the
//! classifier and the paint backends.
//!
//! # Painting order and stacking contexts
//!
//! Blitz builds the paint tree after layout: each node lists the children it paints in order
//! (in-flow, floats, then positioned with `z-index: auto`), and each stacking-context root lists
//! the descendants with a non-zero `z-index` that were hoisted into it, sorted by `z-index`.
//! The walk reads those lists, so the order is Blitz's, which follows Appendix E: the root's own
//! background and border, negative `z-index` contexts, the paint children, then positive ones.
//! A node that forms a stacking context here (opacity below 1, a transform, filter,
//! backdrop-filter, blend mode, mask, clip-path, `isolation: isolate`, a positioned box with a
//! `z-index`, a fixed or sticky box, `will-change`, or `contain: paint`) is wrapped in a
//! push/pop pair that carries those effects. Blitz does not treat a blend mode, `will-change`
//! or `contain: paint` as a context root on its own, so a descendant with a non-zero `z-index`
//! under such a node is ordered against the nearest context Blitz knows, not against it.
//!
//! # Coordinates
//!
//! Every item is in document CSS pixels with scroll offsets already applied to the content of
//! scroll containers (a clip carries the offset it used, see [`ScrollRegion`](crate::domain::clip::ScrollRegion)).
//! A stacking context's `transform` maps document-space points of its subtree, so it already
//! includes the move to and from the transform origin. The viewport scroll is not applied:
//! `position: fixed` content is placed as if the viewport were at the top.
//!
//! The walk uses an explicit stack, so the document depth cannot overflow the thread stack; the
//! number of items is capped by [`Limits::max_display_items`](super::Limits).
//!
//! `border-image`: see [`DiagnosticKind::BorderImageSkipped`].

#![expect(
    clippy::suboptimal_flops,
    clippy::many_single_char_names,
    reason = "geometry and colour maths is written one term per axis, as in the specs"
)]

mod background;
mod border;
mod clip_path;
mod color;
mod diagnostics;
mod effects;
mod element;
mod geometry;
mod gradient;
mod replaced;
mod resources;
mod text;
mod walk;

#[cfg(test)]
mod tests;

use blitz_dom::BaseDocument;

use crate::domain::build_report::DisplayListBuild;
use crate::domain::display_list::DisplayList;
use crate::domain::item::DisplayItem;

use super::document::EngineDocument;
use super::error::EngineError;
use super::limits::{LimitKind, widen};

use diagnostics::DiagnosticKind;
use diagnostics::Diagnostics;
pub(super) use resources::BlobCache;
use resources::Resources;

/// The state of one build.
pub(super) struct Ctx<'a> {
    doc: &'a BaseDocument,
    items: Vec<DisplayItem>,
    max_items: usize,
    overflowed: bool,
    resources: Resources<'a>,
    diag: Diagnostics,
    /// The device pixel ratio of the viewport.
    scale: f32,
    /// The element whose background colour went to the canvas instead of its own box.
    canvas_source: Option<blitz_dom::NodeId>,
}

impl Ctx<'_> {
    /// Adds an item unless the cap is reached, in which case the build is marked as overflowed.
    fn emit(&mut self, item: DisplayItem) {
        if self.items.len() >= self.max_items {
            self.overflowed = true;
        } else {
            self.items.push(item);
        }
    }
}

impl EngineDocument {
    /// Builds the display list of the resolved document.
    ///
    /// Call [`resolve`](Self::resolve) first. A document whose tree changed since the last
    /// resolve is refused rather than walked, because Blitz would read layout that no longer
    /// matches it.
    ///
    /// ```
    /// # #[cfg(feature = "document")]
    /// # {
    /// use ohmy::adapters::secondary::engine::{EngineDocument, EngineOptions};
    ///
    /// let mut doc = EngineDocument::from_html(
    ///     "<body style='margin:0'><div style='width:50px;height:20px;background:#f00'></div></body>",
    ///     EngineOptions::default(),
    /// )
    /// .expect("parses");
    /// doc.resolve(0.0).expect("resolves");
    /// let build = doc.build_display_list().expect("builds");
    /// assert!(!build.list.items().is_empty());
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NeedsResolve`] after a tree change, [`EngineError::Poisoned`] on a
    /// document whose engine panicked, [`EngineError::EnginePanic`] when reading the tree
    /// panicked (the document is then poisoned), and [`EngineError::LimitExceeded`] with
    /// [`LimitKind::DisplayItems`] when the document would produce more items than the limit.
    pub fn build_display_list(&self) -> Result<DisplayListBuild, EngineError> {
        self.check_layout_fresh("build_display_list")?;
        let limits = self.limits;
        let image_budget = limits.max_total_image_pixels.saturating_mul(4);
        let (items, overflowed, resources, diag) = self.guard("build_display_list", |doc| {
            let mut ctx = Ctx {
                doc,
                items: Vec::new(),
                max_items: limits.max_display_items,
                overflowed: false,
                resources: Resources::new(image_budget, &self.blobs),
                diag: Diagnostics::default(),
                scale: doc.viewport().scale(),
                canvas_source: None,
            };
            walk::run(&mut ctx);
            (
                ctx.items,
                ctx.overflowed,
                ctx.resources.into_table(),
                ctx.diag,
            )
        })?;
        if overflowed {
            return Err(EngineError::LimitExceeded {
                limit: LimitKind::DisplayItems,
                observed: widen(items.len()).saturating_add(1),
                max: widen(limits.max_display_items),
            });
        }
        let list = DisplayList::new(items).map_err(|_| EngineError::EnginePanic {
            stage: "build_display_list",
            message: "the builder produced an unbalanced display list".to_owned(),
        })?;
        Ok(DisplayListBuild {
            list,
            resources,
            diagnostics: diag.into_vec(),
        })
    }
}
