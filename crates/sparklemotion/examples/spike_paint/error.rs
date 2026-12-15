//! The one error type the spike raises itself.

use std::fmt;

/// A failure the spike reports instead of panicking.
#[derive(Debug)]
pub(super) struct SpikeError(pub(super) String);

impl fmt::Display for SpikeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SpikeError {}
