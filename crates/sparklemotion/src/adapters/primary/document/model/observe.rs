//! Intersection observers: which targets show inside their root, reported when a target crosses
//! one of its observer's thresholds.
//!
//! Evaluated after a new display list and after a scroll, never on an idle frame. The ratio is
//! the domain's (`domain::intersection`); here are the rectangles and the bookkeeping.

use std::rc::Rc;

use gpui::{App, Window};

use crate::domain::geometry::Rect;
use crate::domain::ids::NodeId;
use crate::domain::intersection::{RootMargin, band, intersect, with_margin};

use super::DocumentModel;

/// What an observer watches against.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct IntersectionOptions {
    /// The element whose box is the root, or `None` for the document's viewport.
    pub root: Option<NodeId>,
    /// Grows or shrinks the root before intersecting.
    pub margin: RootMargin,
    /// Ratios to report crossings of, between 0 and 1. Empty means `[0]`.
    pub thresholds: Vec<f32>,
}

/// One target's state, as reported to an observer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IntersectionEntry {
    /// The observed element.
    pub target: NodeId,
    /// It touches the root.
    pub is_intersecting: bool,
    /// The share of its area inside the root.
    pub intersection_ratio: f32,
    /// Its border box, in viewport CSS pixels.
    pub bounds: Rect,
}

/// An observer's callback.
pub(in crate::adapters::primary::document) type ObserverCallback =
    Rc<dyn Fn(&[IntersectionEntry], &mut Window, &mut App)>;

/// Identifies an observer for [`unobserve`](super::super::HtmlDocument::unobserve).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ObserverId(u64);

pub(in crate::adapters::primary::document) struct Observer {
    id: ObserverId,
    options: IntersectionOptions,
    /// Targets and the band each was last reported in (`None` before the first report).
    targets: Vec<(NodeId, Option<usize>)>,
    callback: ObserverCallback,
}

/// Observers and the reports waiting to be delivered.
#[derive(Default)]
pub(in crate::adapters::primary::document) struct Observers {
    list: Vec<Observer>,
    next: u64,
    pending: Vec<(ObserverCallback, Vec<IntersectionEntry>)>,
}

impl DocumentModel {
    /// Starts observing `targets`; the first evaluation reports every target.
    pub(in crate::adapters::primary::document) fn add_observer(
        &mut self,
        mut options: IntersectionOptions,
        targets: &[NodeId],
        callback: ObserverCallback,
    ) -> ObserverId {
        options.thresholds.retain(|t| t.is_finite());
        options
            .thresholds
            .iter_mut()
            .for_each(|t| *t = t.clamp(0.0, 1.0));
        options.thresholds.sort_by(f32::total_cmp);
        if options.thresholds.is_empty() {
            options.thresholds.push(0.0);
        }
        let id = ObserverId(self.observers.next);
        self.observers.next = self.observers.next.wrapping_add(1);
        self.observers.list.push(Observer {
            id,
            options,
            targets: targets.iter().map(|t| (*t, None)).collect(),
            callback,
        });
        self.observe();
        id
    }

    /// Stops an observer.
    pub(in crate::adapters::primary::document) fn remove_observer(&mut self, id: ObserverId) {
        self.observers.list.retain(|o| o.id != id);
    }

    /// Evaluates every observer against the current layout and queues the reports of targets
    /// that crossed a threshold.
    pub(in crate::adapters::primary::document) fn observe(&mut self) {
        if self.observers.list.is_empty() {
            return;
        }
        let Some(viewport) = self.viewport() else {
            return;
        };
        let viewport = Rect::from_xywh(0.0, 0.0, viewport.size.width.0, viewport.size.height.0);
        let mut observers = std::mem::take(&mut self.observers.list);
        for observer in &mut observers {
            let root = match observer.options.root {
                None => Some(viewport),
                Some(node) => self
                    .engine
                    .rect_of(node)
                    .ok()
                    .and_then(|r| r.intersect(viewport)),
            };
            let Some(root) = root.map(|r| with_margin(r, observer.options.margin)) else {
                continue;
            };
            let mut entries = Vec::new();
            for (target, last) in &mut observer.targets {
                let Ok(bounds) = self.engine.rect_of(*target) else {
                    continue;
                };
                let hit = intersect(bounds, root);
                let now = band(&observer.options.thresholds, hit);
                if *last != Some(now) {
                    *last = Some(now);
                    entries.push(IntersectionEntry {
                        target: *target,
                        is_intersecting: hit.is_intersecting,
                        intersection_ratio: hit.ratio,
                        bounds,
                    });
                }
            }
            if !entries.is_empty() {
                self.observers
                    .pending
                    .push((Rc::clone(&observer.callback), entries));
            }
        }
        self.observers.list = observers;
    }

    /// The reports waiting to be delivered.
    pub(in crate::adapters::primary::document) fn take_observations(
        &mut self,
    ) -> Vec<(ObserverCallback, Vec<IntersectionEntry>)> {
        std::mem::take(&mut self.observers.pending)
    }
}
