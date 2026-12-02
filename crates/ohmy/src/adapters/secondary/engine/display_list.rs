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
//! under such a node is ordered against the nearest context Blitz knows, not against it. A
//! static flex or grid item with a non-zero `z-index` is a context too. Two more Blitz gaps (an
//! out-of-flow box hoisted out of a plain `opacity` ancestor, and floats painted after the
//! inline text of their block) are described in `docs/architecture.md`.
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
//! number of items is capped by [`Limits::max_display_items`](super::Limits) and the payload
//! (items, glyphs, shadow layers, gradient stops) by `max_display_payload`.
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
mod clip_text;
mod color;
mod diagnostics;
mod effects;
mod element;
mod font_meta;
mod geometry;
mod gradient;
mod replaced;
mod resources;
mod text;
mod walk;

#[cfg(test)]
mod tests;

use std::collections::HashSet;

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

/// The most entries one shadow list or background layer list keeps. Lists past it lose their
/// lowest layers and the build reports [`DiagnosticKind::ListTruncated`].
pub(super) const MAX_LIST: usize = 64;
/// The most stops one gradient may have; a gradient over it is not painted.
pub(super) const MAX_STOPS: usize = 256;

/// A limit the build crossed: which one, the value that crossed it, and the cap.
#[derive(Clone, Copy)]
struct Refusal {
    limit: LimitKind,
    observed: usize,
    max: usize,
}

/// The state of one build.
pub(super) struct Ctx<'a> {
    doc: &'a BaseDocument,
    items: Vec<DisplayItem>,
    max_items: usize,
    max_payload: usize,
    /// Payload used so far: items, glyphs, shadow layers and gradient stops.
    payload: usize,
    refusal: Option<Refusal>,
    resources: Resources<'a>,
    diag: Diagnostics,
    /// The device pixel ratio of the viewport.
    scale: f32,
    /// The element whose background colour went to the canvas instead of its own box.
    canvas_source: Option<blitz_dom::NodeId>,
    /// Elements whose CSS says `background-clip: text`, which the style engine drops.
    clip_text: HashSet<blitz_dom::NodeId>,
}

impl Ctx<'_> {
    /// Adds an item unless a cap is reached, in which case the build is refused.
    fn emit(&mut self, item: DisplayItem) {
        if self.items.len() >= self.max_items {
            self.refuse(
                LimitKind::DisplayItems,
                self.items.len().saturating_add(1),
                self.max_items,
            );
        } else if self.charge(1) {
            self.items.push(item);
        }
    }

    /// Charges `units` of payload before the memory for them is allocated. Returns false, and
    /// refuses the build, when the cap would be crossed.
    const fn charge(&mut self, units: usize) -> bool {
        let total = self.payload.saturating_add(units);
        if total > self.max_payload {
            self.refuse(LimitKind::DisplayPayload, total, self.max_payload);
            false
        } else {
            self.payload = total;
            true
        }
    }

    /// How many more payload units fit, so a loop can stop collecting at the cap.
    const fn room(&self) -> usize {
        self.max_payload.saturating_sub(self.payload)
    }

    const fn refuse(&mut self, limit: LimitKind, observed: usize, max: usize) {
        if self.refusal.is_none() {
            self.refusal = Some(Refusal {
                limit,
                observed,
                max,
            });
        }
    }

    const fn refused(&self) -> bool {
        self.refusal.is_some()
    }
}

impl EngineDocument {
    /// Builds the display list of the resolved document.
    ///
    /// Call [`resolve`](Self::resolve) first. A document that was never resolved, or whose tree
    /// changed since the last resolve, is refused rather than walked: an unresolved one would
    /// give an empty list that looks valid, and a changed one would read layout that no longer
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
    /// Returns [`EngineError::NeedsResolve`] before the first resolve and after a tree change, [`EngineError::Poisoned`] on a
    /// document whose engine panicked, [`EngineError::EnginePanic`] when reading the tree
    /// panicked (the document is then poisoned), and [`EngineError::LimitExceeded`] with
    /// [`LimitKind::DisplayItems`] when the document would produce more items than the limit, or
    /// [`LimitKind::DisplayPayload`] when the items, glyphs, shadow layers and gradient stops
    /// together would pass the payload limit.
    pub fn build_display_list(&self) -> Result<DisplayListBuild, EngineError> {
        self.check_resolved("build_display_list")?;
        let limits = self.limits;
        let image_budget = limits.max_total_image_pixels.saturating_mul(4);
        let (items, refusal, resources, diag) = self.guard("build_display_list", |doc| {
            let mut ctx = Ctx {
                doc,
                items: Vec::new(),
                max_items: limits.max_display_items,
                max_payload: limits.max_display_payload,
                payload: 0,
                refusal: None,
                resources: Resources::new(image_budget, &self.blobs),
                diag: Diagnostics::default(),
                scale: doc.viewport().scale(),
                canvas_source: None,
                clip_text: clip_text::elements(doc),
            };
            walk::run(&mut ctx);
            (ctx.items, ctx.refusal, ctx.resources.into_table(), ctx.diag)
        })?;
        if let Some(refusal) = refusal {
            return Err(EngineError::LimitExceeded {
                limit: refusal.limit,
                observed: widen(refusal.observed),
                max: widen(refusal.max),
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
