//! Walking a display list in paint order.

use std::fmt;
use std::sync::Arc;

use gpui::{ContentMask, Pixels, Point, RenderImage, Window};

use crate::domain::classifier::{self, Decision, RasterReason};
use crate::domain::clip::ClipShape;
use crate::domain::display_list::DisplayList;
use crate::domain::geometry::{Rect, Scale};
use crate::domain::item::DisplayItem;
use crate::domain::resources::ResourceTable;

use super::convert::{self, Place};
use super::fonts::FontRegistry;
use super::images::{self, ImageCache};
use super::item::{self, Scope};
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
    /// GPUI images made from raster output over the painter's lifetime.
    pub raster_images: u64,
    /// Decoded images held now.
    pub cached_images: usize,
    /// `Window::drop_image` calls that failed. The tile stays in GPUI's atlas until the window
    /// closes.
    pub release_failures: u64,
}

/// Paints display lists into a window and keeps what must survive between frames: registered
/// fonts, decoded images, and what was reported.
///
/// ```
/// use ohmy::adapters::primary::paint::Painter;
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
    // Raster output of the previous frame, released at the start of the next one.
    rasters: Vec<Arc<RenderImage>>,
    raster_images: u64,
    release_failures: u64,
    frames: u64,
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

    /// Paints `list` with its document origin at `origin` in the window. Call it from an
    /// element's paint phase.
    pub fn paint(
        &mut self,
        window: &mut Window,
        origin: Point<Pixels>,
        list: &DisplayList,
        resources: &ResourceTable,
    ) {
        self.frames = self.frames.saturating_add(1);
        // TODO(T10): cache raster output instead of rebuilding it every frame.
        for image in std::mem::take(&mut self.rasters) {
            self.release(window, image);
        }
        let items = list.items();
        let walk = Walk {
            items,
            decisions: classifier::classify_list(list),
            ends: scope_ends(items),
            resources,
            place: Place { origin },
            scale: Scale::new(window.scale_factor()).unwrap_or(Scale::IDENTITY),
        };
        self.walk(window, &walk, 0, items.len(), 1.0);
        for image in self.images.retire_unused() {
            self.release(window, image);
        }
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
            cached_images: self.images.len(),
            release_failures: self.release_failures,
        }
    }

    fn release(&mut self, window: &mut Window, image: Arc<RenderImage>) {
        if window.drop_image(image).is_err() {
            self.release_failures = self.release_failures.saturating_add(1);
        }
    }

    /// Paints `items[start..end]`, which holds whole scopes only.
    fn walk(&mut self, window: &mut Window, walk: &Walk<'_>, start: usize, end: usize, alpha: f32) {
        let mut index = start;
        while index < end {
            let Some(item) = walk.items.get(index) else {
                return;
            };
            let decision = walk.decision(index, item);
            let close = walk.ends.get(index).copied().flatten().unwrap_or(index);
            if let Decision::Raster(reason) = decision {
                if self.rasterize(window, walk, index, close, reason) {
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
                DisplayItem::PushClip(clip) => {
                    let area = match &clip.shape {
                        ClipShape::Rect(rect) => Some(*rect),
                        ClipShape::Rounded(rounded) => Some(rounded.rect),
                        ClipShape::Path(path) => item::path_bounds(&path.commands),
                    };
                    let mask = area.map(|rect| ContentMask {
                        bounds: walk.place.bounds(rect),
                    });
                    window.with_content_mask(mask, |window| {
                        self.walk(window, walk, index.saturating_add(1), close, alpha);
                    });
                    index = close.saturating_add(1);
                }
                DisplayItem::PushStackingContext(context) => {
                    let inner = alpha * context.opacity.get();
                    self.walk(window, walk, index.saturating_add(1), close, inner);
                    index = close.saturating_add(1);
                }
                DisplayItem::PopClip(_) | DisplayItem::PopStackingContext(_) => {
                    index = index.saturating_add(1);
                }
                DisplayItem::Fill(_)
                | DisplayItem::Border(_)
                | DisplayItem::BoxShadow(_)
                | DisplayItem::GlyphRun(_)
                | DisplayItem::Image(_)
                | DisplayItem::Path(_) => {
                    self.primitive(window, walk, item, alpha);
                    index = index.saturating_add(1);
                }
            }
        }
    }

    fn primitive(&mut self, window: &mut Window, walk: &Walk<'_>, item: &DisplayItem, alpha: f32) {
        let mut scope = Scope {
            place: walk.place,
            alpha,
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
            | DisplayItem::PopStackingContext(_) => {}
        }
    }

    /// Sends `items[start..=close]` to the raster port and paints what comes back. False when
    /// there is no port or it produced nothing.
    fn rasterize(
        &mut self,
        window: &mut Window,
        walk: &Walk<'_>,
        start: usize,
        close: usize,
        reason: RasterReason,
    ) -> bool {
        let Some(rasterizer) = self.raster.as_mut() else {
            return false;
        };
        let Some(part) = walk.items.get(start..=close) else {
            return false;
        };
        let Ok(items) = DisplayList::new(part.to_vec()) else {
            return false;
        };
        let Some(bounds) = covered(part) else {
            return false;
        };
        let key = RasterKey::new(part, bounds.origin, walk.scale, reason);
        let request = RasterRequest {
            items: &items,
            resources: walk.resources,
            reason,
            bounds,
            scale: walk.scale,
            key,
        };
        let Some(RasterOutput { image, rect }) = rasterizer.rasterize(&request) else {
            return false;
        };
        let Some(decoded) = images::decode(&image) else {
            return false;
        };
        let bounds = walk.place.bounds(rect);
        let corners = convert::corners(crate::domain::geometry::CornerRadii::ZERO);
        let drawn = window.paint_image(
            bounds,
            bounds,
            corners,
            Arc::clone(&decoded.image),
            0,
            false,
        );
        self.raster_images = self.raster_images.saturating_add(1);
        self.rasters.push(decoded.image);
        drawn.is_ok()
    }
}

/// What a walk over one list needs, computed once per frame.
struct Walk<'a> {
    items: &'a [DisplayItem],
    decisions: Vec<Decision>,
    /// For each push, the index of its pop.
    ends: Vec<Option<usize>>,
    resources: &'a ResourceTable,
    place: Place,
    scale: Scale,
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
            | DisplayItem::Path(_) => {}
        }
    }
    ends
}

/// The area a part of a list covers, before effects grow it. A clip bounds what is inside it.
fn covered(part: &[DisplayItem]) -> Option<Rect> {
    if let Some(DisplayItem::PushClip(clip)) = part.first() {
        return match &clip.shape {
            ClipShape::Rect(rect) => Some(*rect),
            ClipShape::Rounded(rounded) => Some(rounded.rect),
            ClipShape::Path(path) => item::path_bounds(&path.commands),
        };
    }
    part.iter().filter_map(area).reduce(union)
}

fn area(item: &DisplayItem) -> Option<Rect> {
    match item {
        DisplayItem::Fill(fill) => Some(fill.shape.rect),
        DisplayItem::Border(border) => Some(border.shape.rect),
        DisplayItem::BoxShadow(shadow) => {
            let reach = shadow.layers.iter().fold(0.0_f32, |reach, layer| {
                let offset = layer.offset_x.get().abs().max(layer.offset_y.get().abs());
                reach.max(layer.blur.get().max(0.0) + layer.spread.get().max(0.0) + offset)
            });
            let r = shadow.shape.rect;
            Some(Rect::from_xywh(
                r.origin.x.get() - reach,
                r.origin.y.get() - reach,
                reach.mul_add(2.0, r.size.width.get()),
                reach.mul_add(2.0, r.size.height.get()),
            ))
        }
        DisplayItem::GlyphRun(run) => {
            let size = run.size.get();
            let xs = run.glyphs.iter().map(|g| g.x.get());
            let left = xs.clone().fold(f32::INFINITY, f32::min).min(0.0);
            let right = xs.fold(f32::NEG_INFINITY, f32::max).max(0.0) + size;
            Some(Rect::from_xywh(
                run.origin.x.get() + left,
                run.origin.y.get() - size,
                right - left,
                size * 1.5,
            ))
        }
        DisplayItem::Image(image) => Some(image.rect),
        DisplayItem::Path(path) => item::path_bounds(&path.path.commands),
        DisplayItem::PushClip(_)
        | DisplayItem::PopClip(_)
        | DisplayItem::PushStackingContext(_)
        | DisplayItem::PopStackingContext(_) => None,
    }
}

fn union(a: Rect, b: Rect) -> Rect {
    let left = a.origin.x.get().min(b.origin.x.get());
    let top = a.origin.y.get().min(b.origin.y.get());
    let right = a.right().get().max(b.right().get());
    let bottom = a.bottom().get().max(b.bottom().get());
    Rect::from_xywh(left, top, right - left, bottom - top)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::clip::{PopClipItem, PushClipItem};
    use crate::domain::color::Rgba;
    use crate::domain::fill::{Fill, FillItem};
    use crate::domain::geometry::RoundedRect;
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
                scroll: None,
            })
        };
        let pop = |n| DisplayItem::PopClip(PopClipItem { node: NodeId(n) });
        let items = [clip(1), clip(2), fill(0.0), pop(2), pop(1)];
        assert_eq!(scope_ends(&items), vec![Some(4), Some(3), None, None, None]);
    }

    #[test]
    fn a_part_covers_the_union_of_its_primitives() {
        let covered = covered(&[fill(0.0), fill(30.0)]);
        assert_eq!(covered, Some(Rect::from_xywh(0.0, 0.0, 40.0, 10.0)));
    }
}
