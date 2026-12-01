//! An estimate of the cascade work a document's selectors cost, taken before the cascade runs.
//!
//! Blitz's cascade cannot be interrupted, and a handful of short rules can make it run for
//! minutes: `p:has(~ p ~ p){color:blue}` is 25 bytes, and over 9 500 sibling `<p>` it took 47 s
//! to resolve in a release build. The cost is not in the number of nodes, which the node limit
//! bounds, but in how many siblings share one parent: a selector that looks along the siblings
//! of every element does that for each of them, and one that has to look at all of them before
//! it fails does it for each element, which is quadratic in the siblings.
//!
//! The shapes that did that when measured (`docs/security.md` has the numbers) are the general
//! sibling combinator `~` and, worse, `~` inside `:has(`. The adjacent combinator `+`, `:nth-*`
//! pseudo-classes, descendant `:has(` and every other combinator measured cheap.
//!
//! So the scans keep two numbers. Each selector gets a weight from the `~` it holds, and the
//! document keeps the most element children any one parent has. The estimate is the summed
//! weight times that count squared, and a document whose estimate is over
//! [`max_selector_work`](super::Limits::max_selector_work) is refused with
//! [`LimitKind::SelectorWork`](super::LimitKind::SelectorWork).
//!
//! This is a model fitted to measurements, not a proof. It bounds the shapes it knows. It does
//! not model a long stylesheet whose every rule matches every element, nor a sub-document in an
//! `<iframe>`. A host that takes fully hostile input still needs a worker thread or a killable
//! process.

use std::sync::atomic::{AtomicU64, Ordering};

use super::limits::{Exceeded, LimitKind, Limits};

/// Weight of each `~` outside a `:has(`. Quadratic in the siblings when the compound on its left
/// is rare (`.x ~ p`): 4.1 s at 4 000 siblings, 32 s at 8 000.
const SIBLING: u64 = 6;

/// Weight of each `~` inside a `:has(`: `p:has(~ p:not(.a))` took 9.8 s at 4 000 siblings, and
/// `p:has(~ p ~ p ~ p)` took 10 s even though every `p` matches.
const HAS_SIBLING: u64 = 16;

/// What one selector holds that costs the cascade time.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct SelectorShape {
    /// `~` outside a `:has(`.
    sibling: u32,
    /// `~` inside any `:has(`, counted as they are read.
    has_sibling: u32,
}

impl SelectorShape {
    /// A `~` combinator, inside a `:has(` or not.
    pub(super) const fn tilde(&mut self, in_has: bool) {
        if in_has {
            self.has_sibling = self.has_sibling.saturating_add(1);
        } else {
            self.sibling = self.sibling.saturating_add(1);
        }
    }

    /// The weight of the selector: zero for one that holds no `~`.
    pub(super) fn weight(self) -> u64 {
        (u64::from(self.has_sibling) * HAS_SIBLING)
            .saturating_add(u64::from(self.sibling) * SIBLING)
    }
}

/// The estimate for a document: the summed weight times the square of the widest sibling run.
pub(super) fn estimate(weight: u64, max_siblings: usize) -> u64 {
    let siblings = u64::try_from(max_siblings).unwrap_or(u64::MAX);
    weight.saturating_mul(siblings.saturating_mul(siblings))
}

/// Fails when the estimate for `weight` and `max_siblings` is over the limit.
pub(super) fn check(limits: &Limits, weight: u64, max_siblings: usize) -> Result<(), Exceeded> {
    limits.check(LimitKind::SelectorWork, estimate(weight, max_siblings))
}

/// The selector weight and the widest sibling run a document has, shared between the document
/// and the provider that answers its fetches, so a stylesheet a loader returns counts like one
/// in the source.
///
/// Both numbers only grow. Removing a node does not lower the sibling count, and removing a
/// `<style>` element does not lower the weight, so the estimate is an upper bound on a document
/// that changes over time. Replacing the text of a `<style>` element does swap its weight.
#[derive(Debug, Default)]
pub(super) struct WorkTally {
    weight: AtomicU64,
    siblings: AtomicU64,
}

impl WorkTally {
    /// Adds weight without checking it, for text the document already holds.
    pub(super) fn add(&self, weight: u64) {
        self.weight
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |w| {
                Some(w.saturating_add(weight))
            })
            .unwrap_or_else(|current| current);
    }

    /// The summed weight so far.
    pub(super) fn weight(&self) -> u64 {
        self.weight.load(Ordering::Relaxed)
    }

    /// The most children any one parent has had.
    pub(super) fn siblings(&self) -> usize {
        usize::try_from(self.siblings.load(Ordering::Relaxed)).unwrap_or(usize::MAX)
    }

    /// Records that a parent has `count` element children, if that is a new high.
    pub(super) fn raise_siblings(&self, count: usize) {
        self.siblings
            .fetch_max(u64::try_from(count).unwrap_or(u64::MAX), Ordering::Relaxed);
    }

    /// Fails when the estimate for what is held is over the limit.
    pub(super) fn check(&self, limits: &Limits) -> Result<(), Exceeded> {
        check(limits, self.weight(), self.siblings())
    }

    /// Takes on `weight` more, unless that puts the estimate over the limit. A refusal leaves
    /// the tally as it was.
    pub(super) fn try_add(&self, weight: u64, limits: &Limits) -> Result<(), Exceeded> {
        self.try_replace(0, weight, limits)
    }

    /// Swaps `old` weight for `new`, unless that puts the estimate over the limit.
    pub(super) fn try_replace(&self, old: u64, new: u64, limits: &Limits) -> Result<(), Exceeded> {
        let before = self.weight();
        let after = before.saturating_sub(old).saturating_add(new);
        check(limits, after, self.siblings())?;
        self.add(new);
        self.weight
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |w| {
                Some(w.saturating_sub(old))
            })
            .unwrap_or_else(|current| current);
        Ok(())
    }

    /// Takes `count` as the new widest sibling run, unless that puts the estimate over the
    /// limit. A refusal leaves the tally as it was.
    pub(super) fn try_raise_siblings(&self, count: usize, limits: &Limits) -> Result<(), Exceeded> {
        if count > self.siblings() {
            check(limits, self.weight(), count)?;
            self.raise_siblings(count);
        }
        Ok(())
    }
}
