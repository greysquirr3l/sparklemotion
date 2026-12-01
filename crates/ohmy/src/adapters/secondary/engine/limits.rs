//! The seam for untrusted-content limits. T07 (untrusted content hardening) fills in the
//! defaults and adds the remaining caps; the engine already honours the two below.
//!
//! One cap is not configurable yet: a document keeps at most 256 resource failures between
//! calls to `take_resource_errors` (`MAX_RECORDED_ERRORS` in the loader module), and the
//! rest are counted in a trailing `LoadError::Overflow`. T07 owns the final limits and
//! should move that constant here as a field.

/// Size caps applied to input from outside. `None` means unlimited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Limits {
    /// Largest HTML or stylesheet text the engine will parse, in bytes.
    pub max_text_bytes: Option<usize>,
    /// Largest single resource a loader may hand to the engine, in bytes.
    pub max_resource_bytes: Option<usize>,
}

impl Limits {
    /// Caps the HTML and stylesheet text size.
    #[must_use]
    pub const fn with_max_text_bytes(mut self, bytes: usize) -> Self {
        self.max_text_bytes = Some(bytes);
        self
    }

    /// Caps the size of a loaded resource.
    #[must_use]
    pub const fn with_max_resource_bytes(mut self, bytes: usize) -> Self {
        self.max_resource_bytes = Some(bytes);
        self
    }

    /// The error for `size` bytes of `what`, if it is over the text cap.
    pub(super) const fn check_text(
        self,
        what: &'static str,
        size: usize,
    ) -> Result<(), super::error::EngineError> {
        match self.max_text_bytes {
            Some(limit) if size > limit => {
                Err(super::error::EngineError::TooLarge { what, size, limit })
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlimited_by_default_and_capped_on_request() {
        assert_eq!(Limits::default().check_text("html", usize::MAX), Ok(()));
        let capped = Limits::default().with_max_text_bytes(4);
        assert_eq!(capped.check_text("html", 4), Ok(()));
        assert!(capped.check_text("html", 5).is_err());
    }
}
