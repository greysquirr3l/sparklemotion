//! Build a frame: tell the engine the environment, resolve, and read back the layout.

use crate::domain::layout_snapshot::LayoutSnapshot;
use crate::domain::viewport::MediaFeatures;

/// The engine side of a frame.
pub trait FrameSource {
    /// Applies the viewport, resolution, colour scheme, and motion preference.
    fn set_media(&mut self, media: MediaFeatures);

    /// Runs the cascade and layout at `now_seconds` on the caller's animation clock.
    fn resolve(&mut self, now_seconds: f64);

    /// The element boxes after the last resolve.
    fn layout_snapshot(&self) -> LayoutSnapshot;
}

/// Resolves a frame and returns its layout. The media features are applied first, so a
/// resize and the restyle it causes land in the same frame.
///
/// ```
/// use ohmy::application::build_frame::{FrameSource, build_frame};
/// use ohmy::domain::layout_snapshot::LayoutSnapshot;
/// use ohmy::domain::viewport::MediaFeatures;
///
/// struct Fake(u32);
/// impl FrameSource for Fake {
///     fn set_media(&mut self, _: MediaFeatures) {}
///     fn resolve(&mut self, _: f64) { self.0 += 1; }
///     fn layout_snapshot(&self) -> LayoutSnapshot { LayoutSnapshot::default() }
/// }
///
/// let mut fake = Fake(0);
/// let snapshot = build_frame(&mut fake, MediaFeatures::default(), 0.0);
/// assert_eq!((fake.0, snapshot.boxes().len()), (1, 0));
/// ```
pub fn build_frame<S: FrameSource>(
    source: &mut S,
    media: MediaFeatures,
    now_seconds: f64,
) -> LayoutSnapshot {
    source.set_media(media);
    source.resolve(now_seconds);
    source.layout_snapshot()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake(Vec<&'static str>);
    impl FrameSource for Fake {
        fn set_media(&mut self, _: MediaFeatures) {
            self.0.push("media");
        }
        fn resolve(&mut self, _: f64) {
            self.0.push("resolve");
        }
        fn layout_snapshot(&self) -> LayoutSnapshot {
            LayoutSnapshot::default()
        }
    }

    #[test]
    fn media_is_applied_before_resolve() {
        let mut fake = Fake::default();
        build_frame(&mut fake, MediaFeatures::default(), 1.5);
        assert_eq!(fake.0, ["media", "resolve"]);
    }
}
