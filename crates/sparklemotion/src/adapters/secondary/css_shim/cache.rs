//! A small cache of shim results, keyed by the text, the environment and the limits, so that
//! switching media features back and forth does not walk the same stylesheets again.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use super::{ShimEnvironment, ShimError, ShimLimits, Shimmed, shim_declarations, shim_stylesheet};

/// Entries kept at most.
const MAX_ENTRIES: usize = 64;

/// Bytes of source and output text kept at most, over every entry.
const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug)]
struct Entry {
    hash: u64,
    declarations: bool,
    env: ShimEnvironment,
    limits: ShimLimits,
    source: String,
    result: Arc<Shimmed>,
}

impl Entry {
    fn bytes(&self) -> usize {
        self.source.len().saturating_add(self.result.css.len())
    }
}

/// Remembers recent shim results that changed the text or depend on the media features.
///
/// A result that changed nothing is not kept, so a large sheet the shim leaves alone is never
/// copied here. A hit compares the whole source text, so a hash collision costs a walk and never
/// a wrong result.
///
/// ```
/// # #[cfg(feature = "document")]
/// # {
/// use sparklemotion::adapters::secondary::css_shim::{ShimCache, ShimEnvironment, ShimLimits};
///
/// let mut cache = ShimCache::default();
/// let env = ShimEnvironment::default();
/// let first = cache.stylesheet(".f:focus-within{}", env, &ShimLimits::default()).expect("shims");
/// let again = cache.stylesheet(".f:focus-within{}", env, &ShimLimits::default()).expect("shims");
/// assert!(std::sync::Arc::ptr_eq(&first, &again));
/// # }
/// ```
#[derive(Debug, Default)]
pub struct ShimCache {
    entries: VecDeque<Entry>,
    bytes: usize,
}

fn hash_of(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl ShimCache {
    /// [`shim_stylesheet`], through the cache.
    ///
    /// # Errors
    ///
    /// As [`shim_stylesheet`].
    pub fn stylesheet(
        &mut self,
        css: &str,
        env: ShimEnvironment,
        limits: &ShimLimits,
    ) -> Result<Arc<Shimmed>, ShimError> {
        self.get_or_run(css, false, env, limits)
    }

    /// [`shim_declarations`], through the cache.
    ///
    /// # Errors
    ///
    /// As [`shim_declarations`].
    pub fn declarations(
        &mut self,
        css: &str,
        env: ShimEnvironment,
        limits: &ShimLimits,
    ) -> Result<Arc<Shimmed>, ShimError> {
        self.get_or_run(css, true, env, limits)
    }

    /// Entries held now.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when nothing is held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn get_or_run(
        &mut self,
        css: &str,
        declarations: bool,
        env: ShimEnvironment,
        limits: &ShimLimits,
    ) -> Result<Arc<Shimmed>, ShimError> {
        let hash = hash_of(css);
        if let Some(found) = self.entries.iter().position(|e| {
            e.hash == hash
                && e.declarations == declarations
                && e.env == env
                && e.limits == *limits
                && e.source == css
        }) && let Some(entry) = self.entries.remove(found)
        {
            let result = Arc::clone(&entry.result);
            self.entries.push_back(entry);
            return Ok(result);
        }
        let result = Arc::new(if declarations {
            shim_declarations(css, env, limits)?
        } else {
            shim_stylesheet(css, env, limits)?
        });
        let entry = Entry {
            hash,
            declarations,
            env,
            limits: *limits,
            source: css.to_owned(),
            result: Arc::clone(&result),
        };
        let worth_keeping = result.rewrites > 0 || result.media_dependent;
        if worth_keeping && entry.bytes() <= MAX_BYTES {
            self.bytes = self.bytes.saturating_add(entry.bytes());
            self.entries.push_back(entry);
            while self.entries.len() > MAX_ENTRIES || self.bytes > MAX_BYTES {
                let Some(old) = self.entries.pop_front() else {
                    break;
                };
                self.bytes = self.bytes.saturating_sub(old.bytes());
            }
        }
        Ok(result)
    }
}
