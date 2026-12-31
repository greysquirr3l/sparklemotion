//! Walking a display list in paint order.

use std::fmt;
use std::ops::RangeInclusive;
use std::sync::Arc;

use gpui::{ContentMask, Pixels, Point, RenderImage, Window};

use crate::domain::classifier::{self, Decision, RasterReason};
use crate::domain::clip::{ClipShape, PushClipItem};
use crate::domain::display_list::DisplayList;
use crate::domain::geometry::Scale;
use crate::domain::item::DisplayItem;
use crate::domain::region;
use crate::domain::resources::ResourceTable;
use crate::domain::slot::SlotItem;
use crate::domain::stacking::PushStackingContextItem;

use super::convert::{self, Place};
use super::fonts::FontRegistry;
use super::images::{self, ImageCache};
use super::item::{self, Scope};
#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
use super::rasters::Budget;
use super::rasters::{self, RasterCache};
use super::report::{Degraded, DegradedKind, Report};
use super::{RasterKey, RasterOutput, RasterPort, RasterRequest};

/// Counters that show whether painting created resources, for tests and diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PaintStats {
    /// Frames painted over the painter's lifetime.
    pub frames: u64,
    /// Fonts registered with GPUI's text system over the painter's lifetime.
    pub font_registrations: u64,
    /// Images decoded (or found undecodable) over the painter's lifetime.
    pub image_decodes: u64,
    /// GPUI images made from raster output over the painter's lifetime: one per rasterisation.
    pub raster_images: u64,
    /// Raster requests answered from the cache over the painter's lifetime, with no
    /// rasterisation and no new GPUI image.
    pub raster_hits: u64,
    /// Rasters held now.
    pub cached_rasters: usize,
    /// Pixel bytes of the rasters held now.
    pub cached_raster_bytes: usize,
    /// Decoded images held now.
    pub cached_images: usize,
    /// `Window::drop_image` calls that failed. The tile stays in GPUI's atlas until the window
    /// closes.
    pub release_failures: u64,
    /// What the paint layers cost, over the painter's lifetime.
    pub cost: crate::domain::frame_cost::LayerCost,
}

/// Paints display lists into a window and keeps what must survive between frames: registered
/// fonts, decoded images, and what was reported.
///
/// ```
/// use sparklemotion::adapters::primary::paint::Painter;
///
/// let mut painter = Painter::new();
/// assert!(painter.take_report().is_empty());
/// assert_eq!(painter.stats().image_decodes, 0);
/// ```
#[derive(Default)]
pub struct Painter {
    fonts: FontRegistry,
    images: ImageCache,
    report: Report,
    raster: Option<Box<dyn RasterPort>>,
    rasters: RasterCache,
    raster_images: u64,
    release_failures: u64,
    frames: u64,
    /// What the paint layers cost, over the painter's lifetime.
    cost: crate::domain::frame_cost::LayerCost,
    /// The cost of the frame being painted, reset when the frame starts.
    frame_cost: crate::domain::frame_cost::LayerCost,
    /// The cost of the last frame that was painted whole.
    last_frame_cost: crate::domain::frame_cost::LayerCost,
    /// The raster time of the walk in progress, so it is charged once, to its own layer.
    raster_in_walk: std::time::Duration,
}

impl fmt::Debug for Painter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Painter")
            .field("stats", &self.stats())
            .field("raster", &self.raster.is_some())
            .finish_non_exhaustive()
    }
}

impl Painter {
    /// A painter with no rasteriser: what GPUI cannot draw is approximated and reported.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A painter that sends what GPUI cannot draw to `port`.
    #[must_use]
    pub fn with_raster(port: Box<dyn RasterPort>) -> Self {
        Self {
            raster: Some(port),
            ..Self::default()
        }
    }

    /// A painter whose raster cache keeps at most `budget`, for tests that make it evict.
    #[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
    pub(super) fn with_raster_budget(port: Box<dyn RasterPort>, budget: Budget) -> Self {
        Self {
            raster: Some(port),
            rasters: RasterCache::new(budget),
            ..Self::default()
        }
    }

    /// The rasters held now, for tests that look them up in GPUI's atlas.
    #[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
    pub(super) fn raster_images(&self) -> Vec<Arc<RenderImage>> {
        self.rasters.images()
    }

    /// Paints `list` with its document origin at `origin` in the window. Call it from an
    /// element's paint phase.
    ///
    /// The spatial tree is resolved here, so a list whose scroll offsets changed paints at the
    /// new offsets without being built again.
    pub fn paint(
        &mut self,
        window: &mut Window,
        origin: Point<Pixels>,
        list: &DisplayList,
        resources: &ResourceTable,
    ) {
        self.paint_with_slots(window, origin, list, resources, &mut |_, _| {});
    }

    /// [`paint`](Self::paint), calling `slots` for each [`SlotItem`] at its place in paint
    /// order, inside the clips around it, so a view painted there sits under what the list
    /// paints after it. A slot inside a part that is rasterised is called after that part,
    /// above it.
    pub fn paint_with_slots(
        &mut self,
        window: &mut Window,
        origin: Point<Pixels>,
        list: &DisplayList,
        resources: &ResourceTable,
        slots: &mut dyn FnMut(&SlotItem, &mut Window),
    ) {
        self.paint_part(
            window,
            origin,
            list,
            resources,
            0..usize::MAX,
            FramePart::Whole,
            slots,
        );
    }

    /// Paints `range` of the items of `list`, which holds whole scopes, as `part` of a frame:
    /// a document paints its content with [`FramePart::Start`] and its top layer, deferred
    /// above everything else in the window, with [`FramePart::End`].
    #[expect(
        clippy::too_many_arguments,
        reason = "the window, the list and its resources, where, which part, and the slot painter"
    )]
    pub fn paint_part(
        &mut self,
        window: &mut Window,
        origin: Point<Pixels>,
        list: &DisplayList,
        resources: &ResourceTable,
        range: std::ops::Range<usize>,
        part: FramePart,
        slots: &mut dyn FnMut(&SlotItem, &mut Window),
    ) {
        let resolved = list.resolved();
        let list: &DisplayList = &resolved;
        if part != FramePart::End {
            self.frames = self.frames.saturating_add(1);
            // A frame that begins here starts its cost here.
            self.frame_cost = crate::domain::frame_cost::LayerCost::default();
            for image in self.rasters.begin_frame() {
                self.release(window, image);
            }
        }
        let items = list.items();
        let walk = Walk {
            items,
            decisions: classifier::classify_list(list),
            ends: scope_ends(items),
            resources,
            scale: Scale::new(window.scale_factor()).unwrap_or(Scale::IDENTITY),
        };
        let end = range.end.min(items.len());
        let ground = Ground {
            place: Place { origin },
            alpha: 1.0,
        };
        self.walk(window, &walk, range.start.min(end), end, ground, slots);
        if part != FramePart::Start {
            self.rasters.end_frame();
            for image in self.images.retire_unused() {
                self.release(window, image);
            }
            // The frame is whole now, so its cost is what it cost.
            self.last_frame_cost = self.frame_cost;
        }
    }

    /// What the last frame that was painted whole cost, in the paint layers.
    ///
    /// The engine's resolve and build are counted by the engine, not here.
    #[must_use]
    pub const fn last_frame_cost(&self) -> crate::domain::frame_cost::LayerCost {
        self.last_frame_cost
    }

    /// The losses noticed since the last call, each kind once for the painter's lifetime.
    pub fn take_report(&mut self) -> Vec<Degraded> {
        self.report.take()
    }

    /// Resource counters.
    #[must_use]
    pub fn stats(&self) -> PaintStats {
        PaintStats {
            frames: self.frames,
            font_registrations: self.fonts.registrations(),
            image_decodes: self.images.decodes(),
            raster_images: self.raster_images,
            raster_hits: self.rasters.hits(),
            cached_rasters: self.rasters.len(),
            cached_raster_bytes: self.rasters.bytes(),
            cached_images: self.images.len(),
            release_failures: self.release_failures,
            cost: self.cost,
        }
    }

    /// What the paint layers cost since the last call, and leaves the counters at zero.
    ///
    /// The engine's resolve and build are counted by the engine, not here.
    #[must_use]
    pub fn take_layer_cost(&mut self) -> crate::domain::frame_cost::LayerCost {
        std::mem::take(&mut self.cost)
    }

    fn release(&mut self, window: &mut Window, image: Arc<RenderImage>) {
        if window.drop_image(image).is_err() {
            self.release_failures = self.release_failures.saturating_add(1);
        }
    }

    /// Paints `items[start..end]`, which holds whole scopes only. `slots` paints the view of
    /// each slot at its place in paint order.
    fn walk(
        &mut self,
        window: &mut Window,
        walk: &Walk<'_>,
        start: usize,
        end: usize,
        ground: Ground,
        slots: &mut SlotPaint<'_>,
    ) {
        let started = std::time::Instant::now();
        self.raster_in_walk = std::time::Duration::ZERO;
        self.walk_items(window, walk, start, end, ground, slots);
        let elapsed = started.elapsed();
        // The raster time is charged to its own layer, so it is not native paint as well.
        let raster = self.raster_in_walk;
        let native = elapsed.saturating_sub(raster);
        self.cost.native_paint += native;
        self.cost.raster += raster;
        self.frame_cost.native_paint += native;
        self.frame_cost.raster += raster;
    }

    /// The walk of [`walk`](Self::walk), without the timing.
    fn walk_items(
        &mut self,
        window: &mut Window,
        walk: &Walk<'_>,
        start: usize,
        end: usize,
        ground: Ground,
        slots: &mut SlotPaint<'_>,
    ) {
        let mut index = start;
        while index < end {
            let Some(item) = walk.items.get(index) else {
                return;
            };
            let decision = walk.decision(index, item);
            let close = walk.ends.get(index).copied().flatten().unwrap_or(index);
            if let Decision::Raster(reason) = decision {
                if self.rasterize(window, walk, ground.place, index..=close, reason) {
                    // The views in the part are not in the raster: they paint above it.
                    for inside in walk.items.get(index..=close).unwrap_or_default() {
                        if let DisplayItem::Slot(slot) = inside {
                            slots(slot, window);
                        }
                    }
                    index = close.saturating_add(1);
                    continue;
                }
                let kind = if self.raster.is_some() {
                    DegradedKind::RasterFailed(reason)
                } else {
                    DegradedKind::Approximated(reason)
                };
                self.report.note(item.node(), kind);
            }
            match item {
                DisplayItem::PushClip(PushClipItem {
                    shape: ClipShape::Text(text),
                    node: _,
                }) => {
                    // GPUI cannot cut a background to glyphs. Cut to its bounds, it would be the
                    // block the text was meant to show through; the text in the background's
                    // colour keeps it readable and close.
                    let colour = walk
                        .items
                        .get(index.saturating_add(1)..close)
                        .unwrap_or_default()
                        .iter()
                        .find_map(|inside| match inside {
                            DisplayItem::Fill(fill) => Some(convert::fill_colour(&fill.fill)),
                            _ => None,
                        });
                    if let Some(colour) = colour {
                        for run in text.runs.iter() {
                            let mut run = run.clone();
                            run.color = colour;
                            run.shadows = Arc::from([]);
                            run.decorations.clear();
                            self.primitive(window, walk, &DisplayItem::GlyphRun(run), ground);
                        }
                    }
                    index = close.saturating_add(1);
                }
                DisplayItem::PushClip(clip) => {
                    let mask = region::clip_bounds(&clip.shape).map(|rect| ContentMask {
                        bounds: ground.place.bounds(rect),
                    });
                    window.with_content_mask(mask, |window| {
                        self.walk(
                            window,
                            walk,
                            index.saturating_add(1),
                            close,
                            ground,
                            &mut *slots,
                        );
                    });
                    index = close.saturating_add(1);
                }
                DisplayItem::PushStackingContext(context) => {
                    let inner = ground.within(context);
                    self.walk(
                        window,
                        walk,
                        index.saturating_add(1),
                        close,
                        inner,
                        &mut *slots,
                    );
                    index = close.saturating_add(1);
                }
                DisplayItem::PopClip(_) | DisplayItem::PopStackingContext(_) => {
                    index = index.saturating_add(1);
                }
                DisplayItem::Slot(slot) => {
                    slots(slot, window);
                    index = index.saturating_add(1);
                }
                DisplayItem::Fill(_)
                | DisplayItem::Border(_)
                | DisplayItem::BoxShadow(_)
                | DisplayItem::GlyphRun(_)
                | DisplayItem::Image(_)
                | DisplayItem::Path(_) => {
                    self.primitive(window, walk, item, ground);
                    index = index.saturating_add(1);
                }
            }
        }
    }

    fn primitive(
        &mut self,
        window: &mut Window,
        walk: &Walk<'_>,
        item: &DisplayItem,
        ground: Ground,
    ) {
        let mut scope = Scope {
            place: ground.place,
            alpha: ground.alpha,
            resources: walk.resources,
            fonts: &mut self.fonts,
            images: &mut self.images,
            report: &mut self.report,
        };
        match item {
            DisplayItem::Fill(fill) => item::fill(window, &scope, fill),
            DisplayItem::Border(border) => item::border(window, &scope, border),
            DisplayItem::BoxShadow(shadow) => item::box_shadow(window, &scope, shadow),
            DisplayItem::GlyphRun(run) => item::glyph_run(window, &mut scope, run),
            DisplayItem::Image(image) => item::image(window, &mut scope, image),
            DisplayItem::Path(path) => item::path(window, &mut scope, path),
            DisplayItem::PushClip(_)
            | DisplayItem::PopClip(_)
            | DisplayItem::PushStackingContext(_)
            | DisplayItem::PopStackingContext(_)
            | DisplayItem::Slot(_) => {}
        }
    }

    /// Sends the items of `part` to the raster port and paints what comes back. False when
    /// there is no port or it produced nothing.
    fn rasterize(
        &mut self,
        window: &mut Window,
        walk: &Walk<'_>,
        place: Place,
        part: RangeInclusive<usize>,
        reason: RasterReason,
    ) -> bool {
        let Some(rasterizer) = self.raster.as_mut() else {
            return false;
        };
        let Some(part) = walk.items.get(part) else {
            return false;
        };
        let Some(bounds) = region::part_area(part) else {
            return false;
        };
        let key = RasterKey::new(part, walk.resources, bounds.origin, walk.scale, reason);
        let placed = if let Some(hit) = self.rasters.get(key, bounds.origin) {
            hit
        } else {
            let Ok(items) = DisplayList::new(part.to_vec()) else {
                return false;
            };
            let request = RasterRequest {
                items: &items,
                resources: walk.resources,
                reason,
                bounds,
                scale: walk.scale,
                key,
            };
            let started = std::time::Instant::now();
            let Some(RasterOutput { image, rect }) = rasterizer.rasterize(&request) else {
                return false;
            };
            self.raster_in_walk += started.elapsed();
            let Some(decoded) = images::decode(&image) else {
                return false;
            };
            self.raster_images = self.raster_images.saturating_add(1);
            let pins = rasters::pins(part, walk.resources);
            self.rasters
                .insert(key, decoded.image, rect, bounds.origin, pins)
        };
        // GPUI snaps image bounds to device pixels itself, so a raster sized in whole device
        // pixels lands 1:1 even when the content sits at a fractional CSS position.
        let bounds = place.bounds(placed.rect);
        let corners = convert::corners(crate::domain::geometry::CornerRadii::ZERO);
        window
            .paint_image(bounds, bounds, corners, placed.image, 0, false)
            .is_ok()
    }
}

/// Paints the view of a slot into the window.
type SlotPaint<'a> = dyn FnMut(&SlotItem, &mut Window) + 'a;

/// What a walk over one list needs, computed once per frame.
struct Walk<'a> {
    items: &'a [DisplayItem],
    decisions: Vec<Decision>,
    /// For each push, the index of its pop.
    ends: Vec<Option<usize>>,
    resources: &'a ResourceTable,
    scale: Scale,
}

/// Where the walk stands: what the stacking contexts around an item do to it when it is painted
/// natively.
#[derive(Debug, Clone, Copy)]
struct Ground {
    /// Where the document's origin is in the window, with the moves of the contexts around.
    place: Place,
    /// The product of the opacities of the contexts around.
    alpha: f32,
}

impl Ground {
    /// Where the walk stands inside `context`. A transform that is more than a move is not drawn
    /// natively: its content is painted here only because the raster layer gave nothing, and it
    /// stays put.
    fn within(self, context: &PushStackingContextItem) -> Self {
        let moved = context.transform.whole_translation().unwrap_or_default();
        Self {
            place: Place {
                origin: self.place.point(moved),
            },
            alpha: self.alpha * context.opacity.get(),
        }
    }
}

impl Walk<'_> {
    /// The decision for an item. Inside a group that is being approximated rather than
    /// rasterised, each item is judged on its own.
    fn decision(&self, index: usize, item: &DisplayItem) -> Decision {
        match self.decisions.get(index) {
            Some(Decision::Raster(RasterReason::InsideRasterGroup)) => {
                classifier::classify_item(item)
            }
            Some(decision) => *decision,
            None => Decision::Native,
        }
    }
}

/// Which part of a frame a paint call covers. The raster cache counts frames, so a frame painted
/// in two calls begins in the first and ends in the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FramePart {
    /// The whole frame.
    Whole,
    /// The first part; another call ends the frame.
    Start,
    /// The last part of a frame another call began.
    End,
}

/// The index of each push's matching pop. The list is balanced, so every push has one.
fn scope_ends(items: &[DisplayItem]) -> Vec<Option<usize>> {
    let mut ends = vec![None; items.len()];
    let mut open = Vec::new();
    for (index, item) in items.iter().enumerate() {
        match item {
            DisplayItem::PushClip(_) | DisplayItem::PushStackingContext(_) => open.push(index),
            DisplayItem::PopClip(_) | DisplayItem::PopStackingContext(_) => {
                if let Some(push) = open.pop()
                    && let Some(slot) = ends.get_mut(push)
                {
                    *slot = Some(index);
                }
            }
            DisplayItem::Fill(_)
            | DisplayItem::Border(_)
            | DisplayItem::BoxShadow(_)
            | DisplayItem::GlyphRun(_)
            | DisplayItem::Image(_)
            | DisplayItem::Path(_)
            | DisplayItem::Slot(_) => {}
        }
    }
    ends
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::clip::PopClipItem;
    use crate::domain::color::Rgba;
    use crate::domain::fill::{Fill, FillItem};
    use crate::domain::geometry::{Rect, RoundedRect};
    use crate::domain::ids::NodeId;

    fn fill(x: f32) -> DisplayItem {
        DisplayItem::Fill(FillItem {
            node: NodeId(1),
            shape: RoundedRect::square(Rect::from_xywh(x, 0.0, 10.0, 10.0)),
            fill: Fill::Solid(Rgba::BLACK),
        })
    }

    #[test]
    fn every_push_knows_its_pop() {
        let clip = |n| {
            DisplayItem::PushClip(PushClipItem {
                node: NodeId(n),
                shape: ClipShape::Rect(Rect::default()),
            })
        };
        let pop = |n| DisplayItem::PopClip(PopClipItem { node: NodeId(n) });
        let items = [clip(1), clip(2), fill(0.0), pop(2), pop(1)];
        assert_eq!(scope_ends(&items), vec![Some(4), Some(3), None, None, None]);
    }
}
