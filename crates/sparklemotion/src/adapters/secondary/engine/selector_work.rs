//! An estimate of the cascade work a document's selectors cost, taken before the cascade runs.
//!
//! Blitz's cascade cannot be interrupted, and a handful of short rules can make it run for
//! minutes: `p:has(~ p ~ p){color:blue}` is 25 bytes, and over 9 500 sibling `<p>` it took 47 s
//! to resolve in a release build. 100 rules of `p.a:not(.zN) + p` take 3 s over
//! the same siblings, and 2 000 of them (100 KB) take 43 s, with no `~` in sight.
//!
//! The cost has three shapes, and the estimate charges each in nanoseconds on the machine the
//! numbers were measured on (`docs/security.md` has the tables):
//!
//! - **Quadratic in the siblings.** A selector that looks along the siblings of every element
//!   (`~`, and `~` inside `:has(`) does that for each of them, and one that has to look at all of
//!   them before it fails does it for each element. Its weight is charged against the square of
//!   the most element children any one parent has.
//! - **Sibling position.** A selector with a `+` or `~` combinator looks at the previous
//!   sibling of each element it is tried on, and the cost of doing that grows with the sibling
//!   count: 3.4 us per rule and element at 9 500 siblings, 1.5 us at 4 000. It is the combinator
//!   and not the `:nth-*` that costs this: a `p.a:not(.zN) + p` rule costs what the same rule
//!   with an `:nth-child(2n+N)` in it does. Each such selector is charged against the number of elements, with a term that
//!   grows with the sibling count. A selector with `:nth-*` and no sibling combinator costs a
//!   fixed amount per element, because the position is counted for each element.
//! - **Rules times elements.** Every selector is tried against the elements its key matches, so
//!   thousands of rules over a wide document cost time even when none is clever. Each token of
//!   each selector is charged against the number of elements.
//!
//! A document whose estimate is over [`max_selector_work`](super::Limits::max_selector_work) is
//! refused with [`LimitKind::SelectorWork`](super::LimitKind::SelectorWork).
//!
//! These terms charge a rule against every element. [`rule_cost`](super::rule_cost::RuleCosts) charges the
//! same rules for the elements they are tried on, and a document must pass both.
//!
//! This is a model fitted to measurements, not a proof. It bounds the shapes it knows and
//! over-charges the common ones. It does not model a sub-document in an `<iframe>` (the engine
//! never builds one), a selector shape nobody measured, or a machine slower than the one the
//! constants came from. A host that takes fully hostile input still needs a worker thread or a
//! killable process.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use blitz_dom::BaseDocument;

use super::limits::{Exceeded, LimitKind, Limits};
use super::rule_cost::{PageShape, RuleCosts};

/// Cost of each `~` outside a `:has(`, in nanoseconds per square of the siblings. Quadratic in
/// the siblings when the compound on its left is rare (`.x ~ p`): 4.1 s at 4 000 siblings, 32 s
/// at 8 000.
const SIBLING: u64 = 240;

/// Cost of each `~` inside a `:has(`: `p:has(~ p:not(.a))` took 9.8 s at 4 000 siblings, and
/// `p:has(~ p ~ p ~ p)` took 10 s even though every `p` matches.
const HAS_SIBLING: u64 = 640;

/// Cost of one selector with an `:nth-*` pseudo-class, per node: about 0.1 us measured for
/// `p.a:nth-child(2n+N)` over 9 500 siblings (1.2 ms a rule, 8 000 rules 9.4 s).
const NTH: u64 = 150;

/// Cost of one selector with a `+` or `~` combinator, per node, before the sibling term: 0.1
/// to 0.15 us, fitted to `p.a:not(.zN) + p`. The `:nth-*` that went with it in the first
/// measurements is not what costs the time: the same rule without it costs the same.
const ADJACENT: u64 = 150;

/// The sibling term of the same cost, in tenths of a nanosecond per sibling and node: 3.4 us per
/// rule and node at 9 500 siblings, 1.5 us at 4 000, 0.9 us at 2 000.
const ADJACENT_PER_TENTHS: u64 = 4;

/// Cost of one token of one selector, per node, in tenths of a nanosecond: 2.5 ns. A rule
/// that is a plain class or tag costs far less (8 000 of them over 9 500 elements cost 0.1 s), but a
/// 100-item `:is(...)` list costs 1.8 ns per token and node, and a list is what a hostile sheet
/// writes.
const TOKEN_TENTHS: u64 = 25;

/// What the selectors of one sheet cost, by shape. See the module docs for the model.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct SelectorWork {
    /// Weight of the sibling combinators, charged against the square of the siblings.
    pub(super) weight: u64,
    /// Selectors with an `:nth-*` pseudo-class and no sibling combinator.
    pub(super) nth: u64,
    /// `+` and `~` combinators, with or without an `:nth-*` in the selector.
    pub(super) adjacent: u64,
    /// Tokens of every selector, charged against the elements.
    pub(super) tokens: u64,
    /// The same selectors, charged only for the elements they are tried on.
    pub(super) rules: RuleCosts,
}

impl SelectorWork {
    /// The sum of two sheets' work.
    pub(super) fn plus(mut self, other: &Self) -> Self {
        self.rules.add(&other.rules);
        Self {
            rules: self.rules,
            weight: self.weight.saturating_add(other.weight),
            nth: self.nth.saturating_add(other.nth),
            adjacent: self.adjacent.saturating_add(other.adjacent),
            tokens: self.tokens.saturating_add(other.tokens),
        }
    }

    /// What is left of `self` after `other` is taken away, never below nothing.
    pub(super) fn minus(mut self, other: &Self) -> Self {
        self.rules.take(&other.rules);
        Self {
            rules: self.rules,
            weight: self.weight.saturating_sub(other.weight),
            nth: self.nth.saturating_sub(other.nth),
            adjacent: self.adjacent.saturating_sub(other.adjacent),
            tokens: self.tokens.saturating_sub(other.tokens),
        }
    }
}

/// What one selector holds that costs the cascade time.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct SelectorShape {
    /// `~` outside a `:has(`.
    sibling: u32,
    /// `~` inside any `:has(`, counted as they are read.
    has_sibling: u32,
    /// `+` combinators.
    adjacent: u32,
    /// An `:nth-child(`, `:nth-last-child(`, `:nth-of-type(` or `:nth-last-of-type(`.
    nth: bool,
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

    /// A `+` combinator.
    pub(super) const fn plus(&mut self) {
        self.adjacent = self.adjacent.saturating_add(1);
    }

    /// An `:nth-*` pseudo-class that counts siblings, given its function name.
    pub(super) fn function(&mut self, name: &str) {
        if [
            "nth-child",
            "nth-last-child",
            "nth-of-type",
            "nth-last-of-type",
        ]
        .iter()
        .any(|nth| name.eq_ignore_ascii_case(nth))
        {
            self.nth = true;
        }
    }

    /// What this selector adds, not counting its tokens.
    pub(super) fn work(self) -> SelectorWork {
        let weight = (u64::from(self.has_sibling) * HAS_SIBLING)
            .saturating_add(u64::from(self.sibling) * SIBLING);
        // Each combinator is another look at a sibling: `p + p + p + p` cost 2.3 times what
        // `p + p` did.
        let combinators = u64::from(self.adjacent)
            .saturating_add(u64::from(self.sibling))
            .saturating_add(u64::from(self.has_sibling));
        let joined = combinators > 0;
        SelectorWork {
            weight,
            nth: u64::from(self.nth && !joined),
            adjacent: combinators,
            tokens: 0,
            rules: RuleCosts::default(),
        }
    }
}

/// The estimate for a document: the work of its selectors against the widest sibling run and
/// the number of elements, in nanoseconds on the machine the constants were measured on.
pub(super) fn estimate(work: &SelectorWork, siblings: usize, elements: usize) -> u64 {
    let siblings = u64::try_from(siblings).unwrap_or(u64::MAX);
    let elements = u64::try_from(elements).unwrap_or(u64::MAX);
    let quadratic = work
        .weight
        .saturating_mul(siblings.saturating_mul(siblings));
    let counted = work.nth.saturating_mul(elements.saturating_mul(NTH));
    let per_node = ADJACENT.saturating_add(siblings.saturating_mul(ADJACENT_PER_TENTHS) / 10);
    let joined = work
        .adjacent
        .saturating_mul(elements.saturating_mul(per_node));
    let tokens = (work
        .tokens
        .saturating_mul(elements.saturating_mul(TOKEN_TENTHS)))
        / 10;
    quadratic
        .saturating_add(counted)
        .saturating_add(joined)
        .saturating_add(tokens)
}

/// Fails when the estimate for `work`, `siblings` and `elements` is over the limit.
pub(super) fn check(
    limits: &Limits,
    work: &SelectorWork,
    siblings: usize,
    elements: usize,
) -> Result<(), Exceeded> {
    limits.check(LimitKind::SelectorWork, estimate(work, siblings, elements))
}

/// The selector work, the widest sibling run and the most elements a document has had, shared
/// between the document and the provider that answers its fetches, so a stylesheet a loader
/// returns counts like one in the source.
///
/// All of it only grows, except the work of a `<style>` element whose text is replaced.
/// Removing a node does not lower the sibling or node count, and removing a `<style>` element
/// does not lower the work, so the estimate is an upper bound on a document that changes over
/// time.
#[derive(Debug, Default)]
pub(super) struct WorkTally {
    weight: AtomicU64,
    nth: AtomicU64,
    adjacent: AtomicU64,
    tokens: AtomicU64,
    siblings: AtomicU64,
    elements: AtomicU64,
    /// The rules by name, and the document as it was last counted.
    rules: Mutex<(RuleCosts, PageShape)>,
}

fn update(cell: &AtomicU64, f: impl Fn(u64) -> u64) {
    cell.try_update(Ordering::Relaxed, Ordering::Relaxed, |v| Some(f(v)))
        .unwrap_or_else(|current| current);
}

impl WorkTally {
    /// Adds work without checking it, for text the document already holds.
    pub(super) fn add(&self, work: &SelectorWork) {
        self.rules().0.add(&work.rules);
        update(&self.weight, |v| v.saturating_add(work.weight));
        update(&self.nth, |v| v.saturating_add(work.nth));
        update(&self.adjacent, |v| v.saturating_add(work.adjacent));
        update(&self.tokens, |v| v.saturating_add(work.tokens));
    }

    fn take(&self, work: &SelectorWork) {
        self.rules().0.take(&work.rules);
        update(&self.weight, |v| v.saturating_sub(work.weight));
        update(&self.nth, |v| v.saturating_sub(work.nth));
        update(&self.adjacent, |v| v.saturating_sub(work.adjacent));
        update(&self.tokens, |v| v.saturating_sub(work.tokens));
    }

    fn rules(&self) -> MutexGuard<'_, (RuleCosts, PageShape)> {
        self.rules.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Counts the elements of `doc` again, for the rules charged by name.
    pub(super) fn count(&self, doc: &BaseDocument) {
        let page = PageShape::of(doc);
        self.rules().1 = page;
    }

    /// The estimate that charges each rule for the elements it is tried on, over the document
    /// as it was last counted.
    pub(super) fn rule_estimate(&self) -> u64 {
        let rules = self.rules();
        rules.0.estimate(&rules.1)
    }

    /// The summed work so far, without the rules by name (see [`rule_estimate`](Self::rule_estimate)).
    pub(super) fn work(&self) -> SelectorWork {
        SelectorWork {
            weight: self.weight.load(Ordering::Relaxed),
            nth: self.nth.load(Ordering::Relaxed),
            adjacent: self.adjacent.load(Ordering::Relaxed),
            tokens: self.tokens.load(Ordering::Relaxed),
            rules: RuleCosts::default(),
        }
    }

    /// The most children any one parent has had.
    pub(super) fn siblings(&self) -> usize {
        usize::try_from(self.siblings.load(Ordering::Relaxed)).unwrap_or(usize::MAX)
    }

    /// The most elements the document has held.
    pub(super) fn elements(&self) -> usize {
        usize::try_from(self.elements.load(Ordering::Relaxed)).unwrap_or(usize::MAX)
    }

    /// Records that a parent has `count` element children, if that is a new high.
    pub(super) fn raise_siblings(&self, count: usize) {
        self.siblings
            .fetch_max(u64::try_from(count).unwrap_or(u64::MAX), Ordering::Relaxed);
    }

    /// Records that the document holds `count` elements, if that is a new high.
    pub(super) fn raise_elements(&self, count: usize) {
        self.elements
            .fetch_max(u64::try_from(count).unwrap_or(u64::MAX), Ordering::Relaxed);
    }

    /// Fails when the estimate for what is held is over the limit.
    pub(super) fn check(&self, limits: &Limits) -> Result<(), Exceeded> {
        check(limits, &self.work(), self.siblings(), self.elements())?;
        limits.check(LimitKind::SelectorWork, self.rule_estimate())
    }

    /// Takes on `work` more, unless that puts the estimate over the limit. A refusal leaves
    /// the tally as it was.
    pub(super) fn try_add(&self, work: &SelectorWork, limits: &Limits) -> Result<(), Exceeded> {
        self.try_replace(&SelectorWork::default(), work, limits)
    }

    /// Swaps `old` work for `new`, unless that puts the estimate over the limit.
    pub(super) fn try_replace(
        &self,
        old: &SelectorWork,
        new: &SelectorWork,
        limits: &Limits,
    ) -> Result<(), Exceeded> {
        let after = self.work().minus(old).plus(new);
        check(limits, &after, self.siblings(), self.elements())?;
        {
            let held = self.rules();
            let mut rules = held.0.clone();
            rules.take(&old.rules);
            rules.add(&new.rules);
            limits.check(LimitKind::SelectorWork, rules.estimate(&held.1))?;
        }
        self.add(new);
        self.take(old);
        Ok(())
    }

    /// Takes `count` as the new widest sibling run, unless that puts the estimate over the
    /// limit. A refusal leaves the tally as it was.
    pub(super) fn try_raise_siblings(&self, count: usize, limits: &Limits) -> Result<(), Exceeded> {
        if count > self.siblings() {
            check(limits, &self.work(), count, self.elements())?;
            self.raise_siblings(count);
        }
        Ok(())
    }

    /// Takes `count` as the new most elements, unless that puts the estimate over the limit. A
    /// refusal leaves the tally as it was.
    pub(super) fn try_raise_elements(&self, count: usize, limits: &Limits) -> Result<(), Exceeded> {
        if count > self.elements() {
            check(limits, &self.work(), self.siblings(), count)?;
            self.raise_elements(count);
        }
        Ok(())
    }
}
