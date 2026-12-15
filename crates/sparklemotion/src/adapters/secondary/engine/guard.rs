//! Containment of panics that start inside Blitz, Stylo, Parley, or Taffy.
//!
//! Hostile input has found panics in all four (an unresolvable URL, an empty `@import`, an
//! enormous `zoom`, a huge `rowspan`), and the engine cannot be patched from here. Every call
//! into Blitz therefore runs under [`contain`], which turns an unwind into
//! [`EngineError::EnginePanic`]. A call that panics may have left the document half-updated, so
//! [`EngineDocument`](super::EngineDocument) is poisoned afterwards and refuses further work.
//!
//! What this does not cover: a stack overflow aborts the process instead of unwinding, and a
//! host built with `panic = "abort"` never unwinds, so `catch_unwind` has nothing to catch.
//! The default panic hook still prints the message to stderr; [`silence_contained_panics`] is an
//! opt-in way to stop that.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Once;

use super::error::EngineError;
use super::loader::shorten;

thread_local! {
    /// True while this thread is inside [`contain`], so the opt-in hook knows the panic is one
    /// the engine will report as an error.
    static CONTAINED: Cell<bool> = const { Cell::new(false) };
}

static HOOK: Once = Once::new();

/// Runs `f` and returns its value, or [`EngineError::EnginePanic`] naming `stage` if it
/// panicked.
pub(super) fn contain<T>(stage: &'static str, f: impl FnOnce() -> T) -> Result<T, EngineError> {
    let outer = CONTAINED.replace(true);
    // Nothing observed after a panic is trusted: the caller poisons its document, and a
    // document that failed to parse is dropped without being read.
    let outcome = catch_unwind(AssertUnwindSafe(f));
    CONTAINED.set(outer);
    outcome.map_err(|payload| EngineError::EnginePanic {
        stage,
        message: shorten(&payload_text(payload.as_ref())),
    })
}

fn payload_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic with no message".to_owned())
}

/// Stops the default panic hook from printing panics the engine contains.
///
/// Without this, a panic inside Blitz is returned as [`EngineError::EnginePanic`] and the
/// standard panic hook still writes its message and location to stderr, because `catch_unwind`
/// runs after the hook. This installs a process-wide hook that skips the message while the
/// panicking thread is inside an engine call, and forwards everything else to the hook that
/// was installed before. Call it once at startup; later calls do nothing. It replaces whatever
/// hook is set at that moment, so install your own first if you have one.
///
/// This does nothing for `panic = "abort"` builds, where a panic ends the process before any
/// handler runs, and nothing for a stack overflow, which aborts without a panic.
pub fn silence_contained_panics() {
    HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !CONTAINED.try_with(Cell::get).unwrap_or(false) {
                previous(info);
            }
        }));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_inside_contain_becomes_an_error() {
        let result = contain("test", || panic!("boom"));
        assert!(
            matches!(result, Err(EngineError::EnginePanic { stage, message: _ }) if stage == "test")
        );
    }

    #[test]
    fn a_value_that_panics_produces_no_error() {
        assert_eq!(contain("test", || 7), Ok(7));
    }

    #[test]
    fn the_hook_can_be_installed() {
        // The hook is process-wide, so this test installs it for the whole test binary. It
        // forwards every panic that is not inside `contain` to the previous hook, so a real
        // failure elsewhere still prints.
        silence_contained_panics();
        let result = contain("test", || panic!("contained"));
        assert!(result.is_err());
    }
}
