//! Present a frame: bring the engine up to date with the environment, the clock and the edits,
//! and keep the display list until one of them changes.
//!
//! A frame with nothing new (same media features, no edit since the last frame, nothing still
//! animating or loading) does no style or layout work and builds nothing: it hands back the
//! frame it presented last. A resize is one resolve and one build.

use std::sync::Arc;

use crate::application::build_display_list::BuildListError;
use crate::domain::binding::Binding;
use crate::domain::display_list::DisplayList;
use crate::domain::geometry::{Point, Px};
use crate::domain::ids::NodeId;
use crate::domain::resources::ResourceTable;
use crate::domain::scroll::{Scrolled, scroll_target};
use crate::domain::snap::{Axis, ScrollKind, SnapContainer, clamp_to_snap, settle as snap_settle};
use crate::domain::spatial::{SpatialId, SpatialKind, SpatialNode};
use crate::domain::viewport::MediaFeatures;

/// The engine side of presenting frames.
pub trait FrameEngine {
    /// The adapter's typed failure.
    type Error;

    /// Applies the viewport, resolution, colour scheme, and motion preference.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for a document the engine could not set up.
    fn set_media(&mut self, media: MediaFeatures) -> Result<(), Self::Error>;

    /// Runs the cascade and layout at `now_seconds` on the caller's clock. Returns true while
    /// the document needs another resolve: an animation runs, or a resource arrived that the
    /// next resolve takes in.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for a document the engine could not lay out.
    fn resolve(&mut self, now_seconds: f64) -> Result<bool, Self::Error>;

    /// Builds the display list of the document as the last resolve left it.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for a document that is stale, poisoned, or over a limit.
    fn build_display_list(
        &self,
    ) -> Result<crate::domain::build_report::DisplayListBuild, Self::Error>;
}

/// How long a scroll takes to reach a snap position, in seconds.
const SNAP_DURATION: f64 = 0.25;

/// What the caller knows about the frame it is about to paint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameInput {
    /// The environment: viewport, resolution, colour scheme, motion, hover.
    pub media: MediaFeatures,
    /// The caller's animation clock, in seconds.
    pub now_seconds: f64,
    /// A number the caller changes whenever it edits the document.
    pub revision: u64,
}

/// A presented frame: the list as the engine built it, the flat list a paint backend walks,
/// and the resources both refer to.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// The list in its spatial tree and clip table.
    pub placed: DisplayList,
    /// The same list resolved to root coordinates with push and pop clips.
    pub flat: DisplayList,
    /// Fonts and images, shared by the frames a scroll makes from this one.
    pub resources: Arc<ResourceTable>,
    /// The revision the frame was built at.
    pub revision: u64,
}

/// Work done over a presenter's lifetime, for tests and diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PresentStats {
    /// Frames asked for.
    pub frames: u64,
    /// Media feature changes passed to the engine.
    pub media_changes: u64,
    /// Resolves: style and layout passes.
    pub resolves: u64,
    /// Display lists built.
    pub builds: u64,
    /// Scrolls applied to the last frame without a resolve or a build.
    pub scrolls: u64,
    /// Frames made from the last one with new values for its bound opacities and transforms,
    /// without a resolve or a build.
    pub rebinds: u64,
}

/// Remembers what the last frame was made from and hands it back while nothing changed.
///
/// ```
/// use sparklemotion::application::present_frame::{FrameEngine, FrameInput, Presenter};
/// use sparklemotion::domain::build_report::DisplayListBuild;
/// use sparklemotion::domain::display_list::DisplayList;
/// use sparklemotion::domain::resources::ResourceTable;
/// use sparklemotion::domain::viewport::MediaFeatures;
///
/// struct Engine;
/// impl FrameEngine for Engine {
///     type Error = ();
///     fn set_media(&mut self, _: MediaFeatures) -> Result<(), ()> { Ok(()) }
///     fn resolve(&mut self, _: f64) -> Result<bool, ()> { Ok(false) }
///     fn build_display_list(&self) -> Result<DisplayListBuild, ()> {
///         Ok(DisplayListBuild {
///             list: DisplayList::default(),
///             resources: ResourceTable::new(),
///             diagnostics: Vec::new(),
///             bindings: Vec::new(),
///             snap: Vec::new(),
///         })
///     }
/// }
///
/// let mut presenter = Presenter::default();
/// let input = FrameInput { media: MediaFeatures::default(), now_seconds: 0.0, revision: 0 };
/// presenter.present(&mut Engine, input).expect("presents");
/// presenter.present(&mut Engine, input).expect("presents again");
/// assert_eq!(presenter.stats().resolves, 1, "the second frame reused the first");
/// ```
#[derive(Debug, Default)]
pub struct Presenter {
    media: Option<MediaFeatures>,
    revision: Option<u64>,
    /// The last resolve asked for another one.
    busy: bool,
    current: Option<Arc<Frame>>,
    /// The opacity and transform transitions of the last build that are still running.
    bindings: Vec<Binding>,
    /// The containers of the last build that snap, with the areas they snap to. A scroll of
    /// one of them is clamped to the positions its areas align at.
    snap: Vec<SnapContainer>,
    /// The frame that scrolled last, the element that owns it, and the offset it came from.
    last_scroll: Option<(SpatialId, NodeId, Point)>,
    /// A scroll that is moving to a snap position.
    settling: Option<Settling>,
    stats: PresentStats,
}

/// A scroll that is moving to a snap position.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Settling {
    /// The frame that scrolls.
    frame: SpatialId,
    /// The element that owns it.
    node: NodeId,
    /// Where it came from.
    from: Point,
    /// Where it is going.
    to: Point,
    /// When it started, on the caller's clock.
    start: f64,
    /// How long it takes, in seconds.
    duration: f64,
}

impl Settling {
    /// How far along the scroll is at `now`, from 0 to 1.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the progress is a fraction, and the offsets it builds are f32"
    )]
    fn progress(&self, now: f64) -> f32 {
        if self.duration <= 0.0 {
            return 1.0;
        }
        let t = ((now - self.start) / self.duration).clamp(0.0, 1.0) as f32;
        // The scroll eases out, so it slows as it arrives.
        1.0 - (1.0 - t).powi(3)
    }

    /// True while the scroll is still moving at `now`.
    fn is_running(&self, now: f64) -> bool {
        now < self.start + self.duration
    }

    /// The offset at `now`.
    fn offset_at(&self, now: f64) -> Point {
        let t = self.progress(now);
        Point::new(
            Px((self.to.x.0 - self.from.x.0).mul_add(t, self.from.x.0)),
            Px((self.to.y.0 - self.from.y.0).mul_add(t, self.from.y.0)),
        )
    }
}

impl Presenter {
    /// The frame for `input`: the last one when nothing changed, otherwise a new one after
    /// passing new media features to the engine, resolving and building.
    ///
    /// # Errors
    ///
    /// Returns [`BuildListError::Source`] when the engine fails and
    /// [`BuildListError::Invalid`] when the list names a resource its table does not hold. The
    /// last good frame stays, and the next call tries again.
    pub fn present<E: FrameEngine>(
        &mut self,
        engine: &mut E,
        input: FrameInput,
    ) -> Result<Arc<Frame>, BuildListError<E::Error>> {
        self.stats.frames = self.stats.frames.saturating_add(1);
        let media_changed = self.media != Some(input.media);
        if !media_changed
            && !self.busy
            && self.revision == Some(input.revision)
            && let Some(frame) = &self.current
        {
            let frame = Arc::clone(frame);
            if self.bindings.is_empty() && self.settling.is_none() {
                return Ok(frame);
            }
            let next = self.rebind(input.now_seconds, true).unwrap_or(frame);
            if self.revision.is_some() {
                return Ok(next);
            }
            // An animation ended on a value its element does not keep: build again now.
        }
        if media_changed {
            engine
                .set_media(input.media)
                .map_err(BuildListError::Source)?;
            self.media = Some(input.media);
            self.stats.media_changes = self.stats.media_changes.saturating_add(1);
        }
        self.busy = engine
            .resolve(input.now_seconds)
            .map_err(BuildListError::Source)?;
        self.stats.resolves = self.stats.resolves.saturating_add(1);
        let mut build = engine
            .build_display_list()
            .map_err(BuildListError::Source)?;
        self.bindings = std::mem::take(&mut build.bindings);
        self.snap = std::mem::take(&mut build.snap);
        build
            .list
            .validate_resources(&build.resources)
            .map_err(BuildListError::Invalid)?;
        self.stats.builds = self.stats.builds.saturating_add(1);
        let flat = build.list.resolved().into_owned();
        let frame = Arc::new(Frame {
            placed: build.list,
            flat,
            resources: Arc::new(build.resources),
            revision: input.revision,
        });
        self.revision = Some(input.revision);
        self.current = Some(Arc::clone(&frame));
        if self.bindings.is_empty() {
            return Ok(frame);
        }
        Ok(self.rebind(input.now_seconds, false).unwrap_or(frame))
    }

    /// Scrolls the frame under `point` (document coordinates) by `by` (positive towards the end
    /// of the content) in the last frame, with no resolve and no build: the scroll frame's
    /// offset changes and the flat list is resolved again. Returns what moved and the element
    /// that owns the frame, so the caller can tell the engine; `None` when nothing could move.
    pub fn scroll(&mut self, point: Point, by: Point) -> Option<(Scrolled, NodeId)> {
        let current = self.current.as_ref()?;
        let moved = scroll_target(current.placed.spatial(), point, by)?;
        self.apply_scroll(moved, ScrollKind::Relative)
    }

    /// Scrolls one frame by `by` in the last frame, as [`scroll`](Self::scroll) does for the
    /// frame under a point: keyboard scrolling and scrolling an element into view.
    pub fn scroll_frame(&mut self, frame: SpatialId, by: Point) -> Option<(Scrolled, NodeId)> {
        let current = self.current.as_ref()?;
        let moved = crate::domain::scroll::scroll_frame(current.placed.spatial(), frame, by)?;
        self.apply_scroll(moved, ScrollKind::Relative)
    }

    /// Scrolls the frame of `node` to `to`, in CSS pixels from the start of its content.
    ///
    /// This is an absolute scroll: it goes to a place rather than moving from one, so a
    /// container that snaps takes the position nearest to it, whichever way it points, and
    /// passes over the areas marked `scroll-snap-stop: always`.
    ///
    /// `None` when `node` does not scroll, or is already at `to`.
    pub fn scroll_to(&mut self, node: NodeId, to: Point) -> Option<(Scrolled, NodeId)> {
        let current = self.current.as_ref()?;
        let frame = current.placed.scroll_frame(node)?;
        let moved = crate::domain::scroll::scroll_to(current.placed.spatial(), frame, to)?;
        self.apply_scroll(moved, ScrollKind::Absolute)
    }

    /// Scrolls the container under `point` to its start or to its end.
    ///
    /// This is an absolute scroll, the way Home and End are: the container goes to the place,
    /// and a container that snaps takes the position nearest to it.
    ///
    /// `None` when no container under `point` scrolls, or is already at that end.
    pub fn scroll_to_edge(&mut self, point: Point, end: bool) -> Option<(Scrolled, NodeId)> {
        let current = self.current.as_ref()?;
        let frame = crate::domain::scroll::frame_at(current.placed.spatial(), point)?;
        let to = if end {
            Point::new(Px(f32::MAX / 4.0), Px(f32::MAX / 4.0))
        } else {
            Point::default()
        };
        let moved = crate::domain::scroll::scroll_to(current.placed.spatial(), frame, to)?;
        self.apply_scroll(moved, ScrollKind::Absolute)
    }

    /// The last frame with its bound opacities and transforms at `now`. A binding that has
    /// ended is dropped; when it ended on a value its element does not keep and `stale_after`
    /// is set, the next frame is built again.
    fn rebind(&mut self, now: f64, stale_after: bool) -> Option<Arc<Frame>> {
        let current = self.current.clone()?;
        let mut placed = current.placed.clone();
        for binding in &self.bindings {
            if let Some(value) = binding.value_at(now) {
                placed.bind(binding.node, &value);
            }
        }
        let ended = self.bindings.iter().any(|b| !b.is_running(now) && !b.holds);
        self.bindings.retain(|b| b.is_running(now));
        if ended && stale_after {
            self.revision = None;
        }
        // The scroll that is settling into a snap position moves the frame it scrolls in.
        if let Some(settling) = self.settling {
            let offset = settling.offset_at(now);
            if placed.set_scroll_offset(settling.frame, offset).is_none() {
                // The frame is gone, so the scroll has nowhere to go.
                self.settling = None;
            } else if !settling.is_running(now) {
                self.settling = None;
            }
        }
        let flat = placed.resolved().into_owned();
        let frame = Arc::new(Frame {
            placed,
            flat,
            resources: Arc::clone(&current.resources),
            revision: current.revision,
        });
        self.stats.rebinds = self.stats.rebinds.saturating_add(1);
        self.current = Some(Arc::clone(&frame));
        Some(frame)
    }

    fn apply_scroll(&mut self, moved: Scrolled, kind: ScrollKind) -> Option<(Scrolled, NodeId)> {
        let current = self.current.as_ref()?;
        let mut placed = current.placed.clone();
        // A container that snaps does not rest between its positions, so the offset the
        // scroll asks for is pulled onto one: the next one in the direction of a scroll that
        // moves, the nearest one to a scroll that goes to a place.
        let wanted = self.snapped(moved.frame, moved.to, kind);
        let to = placed.set_scroll_offset(moved.frame, wanted)?;
        let node = usize::try_from(moved.frame.0)
            .ok()
            .and_then(|i| placed.spatial().get(i))?
            .node;
        let flat = placed.resolved().into_owned();
        self.current = Some(Arc::new(Frame {
            placed,
            flat,
            resources: Arc::clone(&current.resources),
            revision: current.revision,
        }));
        self.stats.scrolls = self.stats.scrolls.saturating_add(1);
        // A scroll of the user's own cancels the scroll that was settling into a position.
        self.settling = None;
        self.last_scroll = Some((moved.frame, node, moved.from));
        Some((Scrolled { to, ..moved }, node))
    }

    /// The offset the frame may reach: the offset the scroll asked for, pulled onto a snap
    /// position when the container snaps.
    fn snapped(&self, frame: SpatialId, wanted: Point, kind: ScrollKind) -> Point {
        let Some(current) = self.current.as_ref() else {
            return wanted;
        };
        let Some(container) = self.snap.iter().find(|c| c.frame == frame) else {
            return wanted;
        };
        let Some(offset) = offset_of(current.placed.spatial(), frame) else {
            return wanted;
        };
        Point::new(
            clamp_to_snap(container, Axis::X, offset.x, wanted.x, kind),
            clamp_to_snap(container, Axis::Y, offset.y, wanted.y, kind),
        )
    }

    /// The offset the container that scrolled last comes to rest at, and the scroll that
    /// takes it there.
    ///
    /// `None` when the container does not snap, or already rests on a position.
    pub fn settle(&mut self, now: f64) -> Option<(NodeId, Point)> {
        let (frame, node, from) = self.last_scroll?;
        let container = self.snap.iter().find(|c| c.frame == frame)?;
        let offset = offset_of(self.current.as_ref()?.placed.spatial(), frame)?;
        let x = snap_settle(container, Axis::X, from.x, offset.x);
        let y = snap_settle(container, Axis::Y, from.y, offset.y);
        let to = Point::new(x.unwrap_or(offset.x), y.unwrap_or(offset.y));
        if to == offset {
            return None;
        }
        self.settling = Some(Settling {
            frame,
            node,
            from: offset,
            to,
            start: now,
            duration: SNAP_DURATION,
        });
        Some((node, to))
    }

    /// The offset the scroll that is settling into a snap position is at, and the element
    /// that scrolls, so the engine can keep its own offset in step.
    #[must_use]
    pub fn settling_offset(&self, now: f64) -> Option<(NodeId, Point)> {
        let settling = self.settling?;
        Some((settling.node, settling.offset_at(now)))
    }

    /// True when the last build had a container that snaps, so a scroll of it may have to
    /// come to rest on a position.
    #[must_use]
    pub const fn snaps(&self) -> bool {
        !self.snap.is_empty()
    }

    /// True when the last resolve asked for another, so the caller should schedule a frame.
    #[must_use]
    pub const fn wants_frame(&self) -> bool {
        self.busy
            || !self.bindings.is_empty()
            || self.settling.is_some()
            || (self.current.is_some() && self.revision.is_none())
    }

    /// The last frame presented, if any.
    #[must_use]
    pub fn current(&self) -> Option<Arc<Frame>> {
        self.current.clone()
    }

    /// Forgets the last frame and the media features, so the next frame starts over. Call it
    /// when the engine document is replaced.
    pub fn reset(&mut self) {
        self.media = None;
        self.revision = None;
        self.busy = false;
        self.current = None;
        self.bindings.clear();
        self.snap.clear();
        self.last_scroll = None;
        self.settling = None;
    }

    /// Work counters.
    #[must_use]
    pub const fn stats(&self) -> PresentStats {
        self.stats
    }
}

/// The offset a scroll frame is at.
fn offset_of(spatial: &[SpatialNode], frame: SpatialId) -> Option<Point> {
    let node = spatial.get(usize::try_from(frame.0).ok()?)?;
    match node.kind {
        SpatialKind::Scroll {
            offset,
            scrollport: _,
            content_size: _,
        } => Some(offset),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::build_report::DisplayListBuild;
    use crate::domain::geometry::{Px, Scale};
    use crate::domain::viewport::Viewport;

    #[derive(Default)]
    struct Fake {
        log: Vec<&'static str>,
        busy_for: u32,
        fail: bool,
    }

    impl FrameEngine for Fake {
        type Error = &'static str;
        fn set_media(&mut self, _: MediaFeatures) -> Result<(), &'static str> {
            self.log.push("media");
            Ok(())
        }
        fn resolve(&mut self, _: f64) -> Result<bool, &'static str> {
            self.log.push("resolve");
            if self.fail {
                return Err("broken");
            }
            self.busy_for = self.busy_for.saturating_sub(1);
            Ok(self.busy_for > 0)
        }
        fn build_display_list(&self) -> Result<DisplayListBuild, &'static str> {
            Ok(DisplayListBuild {
                list: DisplayList::default(),
                resources: ResourceTable::new(),
                diagnostics: Vec::new(),
                bindings: Vec::new(),
                snap: Vec::new(),
            })
        }
    }

    fn input(width: f32, revision: u64) -> FrameInput {
        let viewport = Viewport::new(Px(width), Px(100.0), Scale::IDENTITY).expect("valid");
        FrameInput {
            media: MediaFeatures {
                viewport,
                ..MediaFeatures::default()
            },
            now_seconds: 0.0,
            revision,
        }
    }

    #[test]
    fn an_idle_frame_does_no_work_and_a_resize_one_resolve() {
        let mut engine = Fake::default();
        let mut presenter = Presenter::default();
        let first = presenter.present(&mut engine, input(100.0, 0)).expect("ok");
        let again = presenter.present(&mut engine, input(100.0, 0)).expect("ok");
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(engine.log, ["media", "resolve"]);
        presenter.present(&mut engine, input(120.0, 0)).expect("ok");
        assert_eq!(engine.log, ["media", "resolve", "media", "resolve"]);
        presenter.present(&mut engine, input(120.0, 1)).expect("ok");
        assert_eq!(engine.log.len(), 5, "an edit resolves without new media");
        assert_eq!(presenter.stats().resolves, 3);
        assert_eq!(presenter.stats().frames, 4);
    }

    #[test]
    fn a_busy_document_resolves_until_it_settles() {
        let mut engine = Fake {
            busy_for: 3,
            ..Fake::default()
        };
        let mut presenter = Presenter::default();
        for _ in 0..5 {
            presenter.present(&mut engine, input(100.0, 0)).expect("ok");
        }
        assert_eq!(presenter.stats().resolves, 3);
        assert!(!presenter.wants_frame());
    }

    #[test]
    fn a_failed_resolve_keeps_the_last_frame_and_retries() {
        let mut engine = Fake::default();
        let mut presenter = Presenter::default();
        presenter.present(&mut engine, input(100.0, 0)).expect("ok");
        engine.fail = true;
        assert_eq!(
            presenter.present(&mut engine, input(100.0, 1)),
            Err(BuildListError::Source("broken"))
        );
        assert!(presenter.current().is_some());
        engine.fail = false;
        presenter
            .present(&mut engine, input(100.0, 1))
            .expect("retries");
        presenter.reset();
        assert!(presenter.current().is_none());
    }
}

#[cfg(test)]
mod scroll_tests {
    use super::*;
    use crate::domain::build_report::DisplayListBuild;
    use crate::domain::display_list::Parts;
    use crate::domain::geometry::{Px, Rect, Size};
    use crate::domain::spatial::{SpatialId, SpatialKind, SpatialNode};

    struct Scroller;

    impl FrameEngine for Scroller {
        type Error = ();
        fn set_media(&mut self, _: MediaFeatures) -> Result<(), ()> {
            Ok(())
        }
        fn resolve(&mut self, _: f64) -> Result<bool, ()> {
            Ok(false)
        }
        fn build_display_list(&self) -> Result<DisplayListBuild, ()> {
            let list = DisplayList::placed(Parts {
                items: Vec::new(),
                places: Vec::new(),
                spatial: vec![
                    SpatialNode::root(NodeId(1), Rect::from_xywh(0.0, 0.0, 100.0, 100.0)),
                    SpatialNode {
                        parent: Some(SpatialId::ROOT),
                        node: NodeId(7),
                        kind: SpatialKind::Scroll {
                            scrollport: Rect::from_xywh(0.0, 0.0, 100.0, 100.0),
                            content_size: Size::new(Px(100.0), Px(150.0)),
                            offset: Point::default(),
                        },
                    },
                ],
                clips: Vec::new(),
            })
            .map_err(drop)?;
            Ok(DisplayListBuild {
                list,
                resources: ResourceTable::new(),
                diagnostics: Vec::new(),
                bindings: Vec::new(),
                snap: Vec::new(),
            })
        }
    }

    #[test]
    fn scrolling_moves_the_last_frame_without_a_resolve() {
        let mut presenter = Presenter::default();
        assert_eq!(presenter.scroll(Point::default(), Point::default()), None);
        let input = FrameInput {
            media: MediaFeatures::default(),
            now_seconds: 0.0,
            revision: 0,
        };
        presenter.present(&mut Scroller, input).expect("presents");
        let down = Point::new(Px(0.0), Px(80.0));
        let (moved, node) = presenter.scroll(Point::default(), down).expect("scrolls");
        assert_eq!((moved.to.y, node), (Px(50.0), NodeId(7)));
        assert_eq!(presenter.scroll(Point::default(), down), None, "at the end");
        let frame = presenter.present(&mut Scroller, input).expect("presents");
        assert_eq!(
            frame.placed.spatial_offsets().get(1).map(|p| p.y),
            Some(Px(-50.0))
        );
        assert_eq!(
            (presenter.stats().resolves, presenter.stats().scrolls),
            (1, 1)
        );
    }
}
