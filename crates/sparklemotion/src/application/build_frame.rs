//! Build a frame: tell the engine the environment, resolve, and read back the layout.

use crate::domain::layout_snapshot::LayoutSnapshot;
use crate::domain::viewport::MediaFeatures;

/// The engine side of a frame.
pub trait FrameSource {
    /// The adapter's typed failure.
    type Error;

    /// Applies the viewport, resolution, colour scheme, and motion preference.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for a document the engine could not set up.
    fn set_media(&mut self, media: MediaFeatures) -> Result<(), Self::Error>;

    /// Runs the cascade and layout at `now_seconds` on the caller's animation clock.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for a document the engine could not lay out.
    fn resolve(&mut self, now_seconds: f64) -> Result<(), Self::Error>;

    /// The element boxes after the last resolve.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for a document the engine could not lay out.
    fn layout_snapshot(&self) -> Result<LayoutSnapshot, Self::Error>;
}

/// Resolves a frame and returns its layout. The media features are applied first, so a
/// resize and the restyle it causes land in the same frame.
///
/// # Errors
///
/// Returns the adapter's error for a document the engine could not lay out.
///
/// ```
/// use sparklemotion::application::build_frame::{FrameSource, build_frame};
/// use sparklemotion::domain::layout_snapshot::LayoutSnapshot;
/// use sparklemotion::domain::viewport::MediaFeatures;
///
/// struct Fake(u32);
/// impl FrameSource for Fake {
///     type Error = ();
///     fn set_media(&mut self, _: MediaFeatures) -> Result<(), ()> { Ok(()) }
///     fn resolve(&mut self, _: f64) -> Result<(), ()> { self.0 += 1; Ok(()) }
///     fn layout_snapshot(&self) -> Result<LayoutSnapshot, ()> { Ok(LayoutSnapshot::default()) }
/// }
///
/// let mut fake = Fake(0);
/// let snapshot = build_frame(&mut fake, MediaFeatures::default(), 0.0).expect("builds");
/// assert_eq!((fake.0, snapshot.boxes().len()), (1, 0));
/// ```
pub fn build_frame<S: FrameSource>(
    source: &mut S,
    media: MediaFeatures,
    now_seconds: f64,
) -> Result<LayoutSnapshot, S::Error> {
    source.set_media(media)?;
    source.resolve(now_seconds)?;
    source.layout_snapshot()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake(Vec<&'static str>);
    impl FrameSource for Fake {
        type Error = ();
        fn set_media(&mut self, _: MediaFeatures) -> Result<(), ()> {
            self.0.push("media");
            Ok(())
        }
        fn resolve(&mut self, _: f64) -> Result<(), ()> {
            self.0.push("resolve");
            Ok(())
        }
        fn layout_snapshot(&self) -> Result<LayoutSnapshot, ()> {
            Ok(LayoutSnapshot::default())
        }
    }

    #[test]
    fn media_is_applied_before_resolve() {
        let mut fake = Fake::default();
        build_frame(&mut fake, MediaFeatures::default(), 1.5).expect("builds");
        assert_eq!(fake.0, ["media", "resolve"]);
    }

    #[test]
    fn a_failed_resolve_stops_the_frame() {
        struct Failing;
        impl FrameSource for Failing {
            type Error = &'static str;
            fn set_media(&mut self, _: MediaFeatures) -> Result<(), &'static str> {
                Ok(())
            }
            fn resolve(&mut self, _: f64) -> Result<(), &'static str> {
                Err("panicked")
            }
            fn layout_snapshot(&self) -> Result<LayoutSnapshot, &'static str> {
                panic!("the snapshot must not be read after a failed resolve");
            }
        }
        assert_eq!(
            build_frame(&mut Failing, MediaFeatures::default(), 0.0),
            Err("panicked")
        );
    }
}
