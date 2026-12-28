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
//! push/pop pair that carries those effects. A static flex or grid item with a non-zero
//! `z-index` is a context too. Where Blitz lists a box outside the group CSS paints it in (an
//! out-of-flow box whose containing block is outside an `opacity` wrapper, a `z-index` box under
//! a blend mode), the walk moves it into the group (see `walk`). Floats painted after the inline
//! text of their block are a remaining Blitz gap, described in `docs/architecture.md`.
//!
//! # Coordinates
//!
//! The list is placed (see [`spatial`](crate::domain::spatial)): every item is in unscrolled
//! document CSS pixels, local to a spatial node, with its clips in the clip table. Scroll
//! containers and the document are scroll frames, `position: fixed` content sits on the root,
//! sticky boxes get sticky frames and transformed boxes reference frames, so a scroll changes
//! the spatial table and no item. An element's place comes from its containing block (see
//! `place`). A stacking context's `transform` maps document-space points of its subtree, so it
//! already includes the move to and from the transform origin.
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
mod caret;
mod clip_path;
mod clip_text;
mod color;
mod controls;
mod diagnostics;
mod effects;
mod element;
mod font_meta;
mod geometry;
mod gradient;
mod paint_order;
mod place;
mod placeholder;

/// A document's placeholder layout contexts (see `placeholder`).
pub(super) type Placeholders = placeholder::Shared;
pub(super) use placeholder::Contexts as PlaceholderContexts;
mod replaced;
mod resources;
mod selection;
mod snap;
mod text;
mod walk;

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};

use blitz_dom::BaseDocument;

use crate::domain::build_report::DisplayListBuild;
use crate::domain::clip::ClipShape;
use crate::domain::display_list::{DisplayList, Parts};
use crate::domain::ids::NodeId as DomainNodeId;
use crate::domain::item::DisplayItem;
use crate::domain::spatial::{ClipId, ClipNode, Place, SpatialId, SpatialKind, SpatialNode};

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
    /// The inline `<svg>` elements Sparklemotion parsed, drawn at the size they are laid out at.
    svgs: &'a super::svg::SvgStore,
    /// The contexts empty fields' placeholders are laid out with.
    placeholders: &'a placeholder::Shared,
    /// The top layer in paint order: skipped where they sit in the tree and walked last.
    top_layer: Vec<blitz_dom::NodeId>,
    /// The top-layer element being walked now, which is not skipped.
    walking_top: Option<blitz_dom::NodeId>,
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
    /// Whether the document is in quirks mode, which changes how a decoration propagates.
    quirks: bool,
    /// The element whose background colour went to the canvas instead of its own box.
    canvas_source: Option<blitz_dom::NodeId>,
    /// Elements whose CSS says `background-clip: text`, which the style engine drops.
    clip_text: HashMap<blitz_dom::NodeId, clip_text::TextLayers>,
    /// The spatial tree so far, root first.
    spatial: Vec<SpatialNode>,
    /// The clip table so far.
    clips: Vec<ClipNode>,
    /// One place per emitted item.
    places: Vec<Place>,
    /// Where the next emitted item goes.
    place: Place,
    /// The clips [`Ctx::push_clip`] replaced, innermost last.
    clip_stack: Vec<Option<ClipId>>,
    /// The scroll frame of the document.
    doc_scroll: SpatialId,
    /// Each element's places, computed once.
    contexts: HashMap<blitz_dom::NodeId, place::NodeCtx>,
    /// The selected text: byte ranges by inline root.
    selection: Vec<(blitz_dom::NodeId, usize, usize)>,
    /// Boxes listed elsewhere that CSS paints inside a stacking context, by that context.
    relocated: HashMap<blitz_dom::NodeId, Vec<(blitz_dom::NodeId, i32)>>,
    /// Elements whose opacity or transform a running transition binds: each gets a stacking
    /// context and a reference frame whatever its value now, for a frame to bind.
    bound: HashSet<blitz_dom::NodeId>,
    /// Step-8 boxes an ancestor has taken to paint in tree order (see `paint_order`), which the
    /// ordinary boxes that list them skip.
    pulled: HashSet<blitz_dom::NodeId>,
    /// The layout tree's pre-order, worked out when a step-8 list first needs sorting.
    tree_order: Option<HashMap<blitz_dom::NodeId, usize>>,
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
            self.places.push(self.place);
        }
    }

    /// Runs `paint`, then moves the items it emitted (with their places) to `at`, before the
    /// items already emitted from there on. For a background that can only be built from the
    /// text painted over it.
    fn emit_before(&mut self, at: usize, paint: impl FnOnce(&mut Self)) {
        let end = self.items.len();
        paint(self);
        let added = self.items.len().saturating_sub(end);
        if added == 0 || at >= end {
            return;
        }
        if let Some(tail) = self.items.get_mut(at..) {
            tail.rotate_right(added);
        }
        if let Some(tail) = self.places.get_mut(at..) {
            tail.rotate_right(added);
        }
    }

    /// Adds a spatial node under `parent` and returns its id. Past the payload cap the build
    /// is refused and `parent` is returned, so the caller's place stays valid.
    fn add_spatial(
        &mut self,
        parent: SpatialId,
        node: DomainNodeId,
        kind: SpatialKind,
    ) -> SpatialId {
        let Ok(id) = u32::try_from(self.spatial.len()) else {
            return parent;
        };
        if !self.charge(1) {
            return parent;
        }
        self.spatial.push(SpatialNode {
            parent: Some(parent),
            node,
            kind,
        });
        SpatialId(id)
    }

    /// Adds a clip inside `at`'s clip, in `at`'s spatial coordinates, and returns its id. Past
    /// the payload cap the build is refused and `at`'s clip is returned.
    fn add_clip(&mut self, at: Place, node: DomainNodeId, shape: ClipShape) -> ClipId {
        let fallback = at.clip.unwrap_or(ClipId(0));
        let Ok(id) = u32::try_from(self.clips.len()) else {
            return fallback;
        };
        if !self.charge(1) {
            return fallback;
        }
        self.clips.push(ClipNode {
            parent: at.clip,
            spatial: at.spatial,
            node,
            shape,
        });
        ClipId(id)
    }

    /// Clips the items emitted until the matching [`pop_clip`](Self::pop_clip).
    fn push_clip(&mut self, node: DomainNodeId, shape: ClipShape) {
        let clip = self.add_clip(self.place, node, shape);
        self.clip_stack.push(self.place.clip);
        self.place.clip = Some(clip);
    }

    /// Ends the clip of the last [`push_clip`](Self::push_clip).
    fn pop_clip(&mut self) {
        if let Some(previous) = self.clip_stack.pop() {
            self.place.clip = previous;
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
    /// use sparklemotion::adapters::secondary::engine::{EngineDocument, EngineOptions};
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
        let started = std::time::Instant::now();
        let result = self.build_display_list_inner();
        let mut cost = self.layer_cost.get();
        cost.build = started.elapsed();
        self.layer_cost.set(cost);
        result
    }

    /// The work [`build_display_list`](Self::build_display_list) does, without the timing.
    fn build_display_list_inner(&self) -> Result<DisplayListBuild, EngineError> {
        self.check_resolved("build_display_list")?;
        let limits = self.limits;
        let image_budget = limits.max_total_image_pixels.saturating_mul(4);
        let bound: HashSet<blitz_dom::NodeId> = self
            .running_bindings()
            .iter()
            .map(|b| super::query::blitz_id(b.node))
            .collect();
        // Elements clipping their background to text: from the shim's custom property when
        // the shim reads the CSS (and only when a sheet used it), else from the CSS source.
        let clip_source = if self.shim.is_none() {
            clip_text::Source::Css
        } else if self.wants_background_clip_text() {
            clip_text::Source::Shim
        } else {
            clip_text::Source::None
        };
        // The snap areas of the document, when it asks for any: the shim moves the three
        // scroll-snap properties to custom properties, and the builder reads them back.
        let wants_snap = self.wants_scroll_snap();
        let (parts, refusal, resources, diag, snap) = self.guard("build_display_list", |doc| {
            let mut ctx = Ctx {
                doc,
                svgs: &self.svgs,
                placeholders: &self.placeholders,
                top_layer: self
                    .top_layer()
                    .into_iter()
                    .map(super::query::blitz_id)
                    .collect(),
                walking_top: None,
                items: Vec::new(),
                max_items: limits.max_display_items,
                max_payload: limits.max_display_payload,
                payload: 0,
                refusal: None,
                resources: Resources::new(image_budget, &self.blobs),
                diag: Diagnostics::default(),
                scale: doc.viewport().scale(),
                quirks: self.in_quirks_mode(),
                canvas_source: None,
                clip_text: clip_text::elements(doc, clip_source),
                spatial: vec![SpatialNode::root(
                    DomainNodeId(0),
                    crate::domain::geometry::Rect::default(),
                )],
                clips: Vec::new(),
                places: Vec::new(),
                place: Place::default(),
                clip_stack: Vec::new(),
                doc_scroll: SpatialId::ROOT,
                contexts: HashMap::new(),
                relocated: HashMap::new(),
                bound: bound.clone(),
                pulled: HashSet::new(),
                tree_order: None,
                selection: selection::ranges(doc),
            };
            walk::run(&mut ctx);
            let snap = if wants_snap {
                snap::collect(&ctx)
            } else {
                Vec::new()
            };
            let parts = Parts {
                items: ctx.items,
                places: ctx.places,
                spatial: ctx.spatial,
                clips: ctx.clips,
            };
            (
                parts,
                ctx.refusal,
                ctx.resources.into_table(),
                ctx.diag,
                snap,
            )
        })?;
        if let Some(refusal) = refusal {
            return Err(EngineError::LimitExceeded {
                limit: refusal.limit,
                observed: widen(refusal.observed),
                max: widen(refusal.max),
            });
        }
        let list = DisplayList::placed(parts).map_err(|e| EngineError::EnginePanic {
            stage: "build_display_list",
            message: format!("the builder produced an invalid display list: {e}"),
        })?;
        Ok(DisplayListBuild {
            list,
            resources,
            diagnostics: diag.into_vec(),
            bindings: self.running_bindings(),
            snap,
        })
    }
}
