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
use crate::domain::geometry::Point;
use crate::domain::ids::NodeId;
use crate::domain::resources::ResourceTable;
use crate::domain::scroll::{Scrolled, scroll_target};
use crate::domain::spatial::SpatialId;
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
/// use ohmy::application::present_frame::{FrameEngine, FrameInput, Presenter};
/// use ohmy::domain::build_report::DisplayListBuild;
/// use ohmy::domain::display_list::DisplayList;
/// use ohmy::domain::resources::ResourceTable;
/// use ohmy::domain::viewport::MediaFeatures;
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
    stats: PresentStats,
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
            if self.bindings.is_empty() {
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
        self.apply_scroll(moved)
    }

    /// Scrolls one frame by `by` in the last frame, as [`scroll`](Self::scroll) does for the
    /// frame under a point: keyboard scrolling and scrolling an element into view.
    pub fn scroll_frame(&mut self, frame: SpatialId, by: Point) -> Option<(Scrolled, NodeId)> {
        let current = self.current.as_ref()?;
        let moved = crate::domain::scroll::scroll_frame(current.placed.spatial(), frame, by)?;
        self.apply_scroll(moved)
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

    fn apply_scroll(&mut self, moved: Scrolled) -> Option<(Scrolled, NodeId)> {
        let current = self.current.as_ref()?;
        let mut placed = current.placed.clone();
        let to = placed.set_scroll_offset(moved.frame, moved.to)?;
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
        Some((Scrolled { to, ..moved }, node))
    }

    /// True when the last resolve asked for another, so the caller should schedule a frame.
    #[must_use]
    pub const fn wants_frame(&self) -> bool {
        self.busy
            || !self.bindings.is_empty()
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
    }

    /// Work counters.
    #[must_use]
    pub const fn stats(&self) -> PresentStats {
        self.stats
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
