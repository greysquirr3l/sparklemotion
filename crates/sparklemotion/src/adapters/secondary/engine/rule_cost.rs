//! What each style rule costs the cascade, charged only for the elements it is tried on.
//!
//! Stylo files a rule under the last compound of its selector: its id, else a class, else its
//! tag, else a list tried on everything. A rule for `.btn` costs nothing on a page with no
//! `.btn`, so a stylesheet can hold thousands of rules and cost little. The estimate in
//! [`selector_work`](super::selector_work) does not know that; this one counts the elements
//! that carry each name, and in return it can charge a rule what it costs.
//!
//! Four things make a rule dear, all measured in `docs/security.md`:
//!
//! - **It matches.** Every element it is tried on costs a little, more when no two elements can
//!   share a style (each has a class of its own).
//! - **It looks at a sibling.** Blitz finds an element's neighbour by searching the parent's
//!   child list for the element, so one step, or one `:last-child`, costs as much as the list is
//!   long.
//! - **It climbs.** A descendant combinator tries the compound on its left on every ancestor.
//! - **It searches.** `:has(` looks through the children, the subtree or the later siblings of
//!   every element it is tried on.
//!
//! A selector is read into a [`Steps`] (what one element costs) and one more for each `:has(`.
//! They only add up, so the rules under one name are kept as one sum.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hasher};

use blitz_dom::{BaseDocument, local_name};

/// One rule tried on one element, in nanoseconds, before its parts: 47 measured for `p` over
/// 9 500 `<p>` with a class each.
const RULE: u64 = 60;
/// One simple selector tried on one element: 25 to 35 measured (`:is(` of eight classes is ten
/// of them and took 330).
pub(super) const PART: u64 = 30;
/// A pseudo-class that is looked up by position, an attribute selector, `:empty`, `:lang(`:
/// 40 to 115 measured.
pub(super) const LOOKUP: u64 = 120;
/// The answer of a `:has(` kept for one element, on top of the search: 230 to 360 measured, and
/// about 43 bytes.
const HAS: u64 = 400;
/// One ancestor or one element of a search visited, before what is tried on it.
const VISIT: u64 = 40;
/// One look at a neighbour, before the search of the child list.
const NEIGHBOUR: u64 = 150;
/// The search of the child list, in tenths of a nanosecond for each child: 1.8 to 2.4 us at
/// 9 500 children, and up to 3 us inside `:has(`.
const NEIGHBOUR_TENTHS: u64 = 4;
/// One sibling passed by a `~`, and its search of the child list in hundredths of a nanosecond:
/// 115 ns at 1 000 siblings, 260 ns at 3 000.
const PASSED: u64 = 80;
const PASSED_HUNDREDTHS: u64 = 8;

fn sum(terms: impl IntoIterator<Item = u64>) -> u64 {
    terms.into_iter().fold(0, u64::saturating_add)
}

/// What a selector does each time it is tried on one element.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Steps {
    /// Nanoseconds that depend on nothing.
    fixed: u64,
    /// Looks at a neighbour: `+`, `:first-child`, `:last-child`.
    neighbours: u64,
    /// `~` combinators, each one a walk along the siblings.
    walks: u64,
    /// The same three, for the compounds that are tried on every ancestor.
    climb_fixed: u64,
    climb_neighbours: u64,
    climb_walks: u64,
}

impl Steps {
    fn zip(self, other: Self, f: impl Fn(u64, u64) -> u64) -> Self {
        Self {
            fixed: f(self.fixed, other.fixed),
            neighbours: f(self.neighbours, other.neighbours),
            walks: f(self.walks, other.walks),
            climb_fixed: f(self.climb_fixed, other.climb_fixed),
            climb_neighbours: f(self.climb_neighbours, other.climb_neighbours),
            climb_walks: f(self.climb_walks, other.climb_walks),
        }
    }

    /// Everything read so far turned out to be left of a descendant combinator.
    fn climb(&mut self) {
        *self = Self {
            climb_fixed: sum([self.climb_fixed, self.fixed, VISIT]),
            climb_neighbours: self.climb_neighbours.saturating_add(self.neighbours),
            climb_walks: self.climb_walks.saturating_add(self.walks),
            ..Self::default()
        };
    }

    /// Nanoseconds for the elements of `tried`, one try each.
    fn cost(self, tried: Tried, page: &PageShape) -> u64 {
        // The child lists on the way to the root share no element, so together they are no
        // longer than the document.
        let line = page
            .siblings
            .saturating_mul(page.depth)
            .min(page.all.elements)
            .max(page.siblings);
        // Each sibling a `~` passes is tried on what stands left of it, neighbours included.
        let looks = self.neighbours.saturating_add(self.climb_neighbours);
        let passing = |siblings: u64, squares: u64| {
            sum([
                siblings.saturating_mul(PASSED.saturating_add(looks.saturating_mul(NEIGHBOUR))),
                squares.saturating_mul(PASSED_HUNDREDTHS) / 100,
                looks.saturating_mul(squares.saturating_mul(NEIGHBOUR_TENTHS) / 10),
            ])
        };
        let scan = |children: u64| children.saturating_mul(NEIGHBOUR_TENTHS) / 10;
        let climbed = sum([
            self.climb_fixed.saturating_mul(page.depth),
            self.climb_neighbours.saturating_mul(
                NEIGHBOUR
                    .saturating_mul(page.depth)
                    .saturating_add(scan(line)),
            ),
            self.climb_walks
                .saturating_mul(passing(line, line.saturating_mul(page.siblings))),
        ]);
        sum([
            self.fixed.saturating_mul(tried.elements),
            self.neighbours.saturating_mul(
                NEIGHBOUR
                    .saturating_mul(tried.elements)
                    .saturating_add(scan(tried.siblings)),
            ),
            self.walks
                .saturating_mul(passing(tried.siblings, tried.squares)),
            climbed.saturating_mul(tried.elements),
        ])
    }
}

/// The elements a rule is tried on.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Tried {
    elements: u64,
    /// The children of each one's parent, summed, and their squares, summed. Text counts: Blitz
    /// searches past it too.
    siblings: u64,
    squares: u64,
}

impl Tried {
    const fn add(&mut self, siblings: u64) {
        self.elements = self.elements.saturating_add(1);
        self.siblings = self.siblings.saturating_add(siblings);
        self.squares = self
            .squares
            .saturating_add(siblings.saturating_mul(siblings));
    }

    /// `count` elements of the longest child list.
    const fn widest(count: u64, page: &PageShape) -> Self {
        let siblings = count.saturating_mul(page.siblings);
        Self {
            elements: count,
            siblings,
            squares: siblings.saturating_mul(page.siblings),
        }
    }
}

/// Where a `:has(` looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Reach {
    /// `:has(> a)`
    Children,
    /// `:has(a)`, `:has(> a b)`
    Subtree,
    /// `:has(+ a)`
    Next,
    /// `:has(~ a)`
    Siblings,
    /// `:has(~ a b)`
    SiblingSubtrees,
}

/// One selector, or the sum of several: what it costs on an element, and what each `:has(` in
/// it searches.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Shape {
    steps: Steps,
    /// The searches, by where they look and whether any element can start one (`true`) or only
    /// the elements the rule is filed under. An answer is kept, so an element searches once.
    searches: BTreeMap<(Reach, bool), Steps>,
}

impl Shape {
    /// Adds nanoseconds that every try costs.
    pub(super) const fn fixed(&mut self, nanoseconds: u64) {
        self.steps.fixed = self.steps.fixed.saturating_add(nanoseconds);
    }

    /// Adds looks at a neighbour.
    pub(super) const fn neighbours(&mut self, count: u64) {
        self.steps.neighbours = self.steps.neighbours.saturating_add(count);
    }

    /// Reads a combinator: what is known so far is left of it.
    pub(super) fn combinator(&mut self, combinator: Combinator) {
        match combinator {
            Combinator::Descendant => self.steps.climb(),
            Combinator::Child => {}
            Combinator::Next => self.neighbours(1),
            Combinator::Later => self.steps.walks = self.steps.walks.saturating_add(1),
        }
        for ((reach, _), steps) in std::mem::take(&mut self.searches) {
            self.search(reach, true, steps);
        }
    }

    fn search(&mut self, reach: Reach, anywhere: bool, steps: Steps) {
        let slot = self.searches.entry((reach, anywhere)).or_default();
        *slot = slot.zip(steps, u64::saturating_add);
    }

    /// Adds a `:has(` that looks for `inner`.
    pub(super) fn has(&mut self, reach: Reach, mut inner: Self) {
        self.fixed(HAS);
        // Going to the next element of the search is a look at a neighbour too.
        inner.fixed(VISIT);
        inner.neighbours(1);
        self.search(reach, false, inner.steps);
        for ((reach, anywhere), steps) in inner.searches {
            self.search(reach, anywhere, steps);
        }
    }

    /// The two together.
    pub(super) fn plus(&mut self, other: &Self) {
        self.steps = self.steps.zip(other.steps, u64::saturating_add);
        for ((reach, anywhere), steps) in &other.searches {
            self.search(*reach, *anywhere, *steps);
        }
    }

    fn minus(&mut self, other: &Self) {
        self.steps = self.steps.zip(other.steps, u64::saturating_sub);
        for (key, steps) in &other.searches {
            if let Some(slot) = self.searches.get_mut(key) {
                *slot = slot.zip(*steps, u64::saturating_sub);
            }
        }
        self.searches.retain(|_, steps| *steps != Steps::default());
    }

    /// Nanoseconds for the `tried` elements of `page` the rules are tried on.
    fn cost(&self, tried: Tried, page: &PageShape) -> u64 {
        let searches = self.searches.iter().map(|((reach, anywhere), steps)| {
            let from = if *anywhere {
                page.all.elements
            } else {
                tried.elements
            };
            let visited = match reach {
                Reach::Children => from.saturating_mul(page.siblings).min(page.all.elements),
                Reach::Subtree => from.min(page.depth).saturating_mul(page.all.elements),
                Reach::Next => from,
                // Only the later ones: half of them, taken over the whole list.
                Reach::Siblings => from.saturating_mul(page.siblings) / 2,
                Reach::SiblingSubtrees => from.saturating_mul(page.all.elements),
            };
            steps.cost(Tried::widest(visited, page), page)
        });
        sum(searches).saturating_add(self.steps.cost(tried, page))
    }
}

/// What joins two compounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Combinator {
    /// Whitespace.
    Descendant,
    /// `>`
    Child,
    /// `+`
    Next,
    /// `~`
    Later,
}

/// The kind of name a rule is filed under, the one Stylo prefers last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum NameOf {
    /// `p`
    Tag,
    /// `.a`
    Class,
    /// `#a`
    Id,
}

/// A name, hashed. Two names with one hash are counted together, which only over-charges.
pub(super) type NameHash = u64;

/// Case is ignored: a quirks-mode document ignores it, and elsewhere it over-charges a little.
pub(super) fn name_hash(of: NameOf, name: &str) -> NameHash {
    let mut hasher = DefaultHasher::new();
    hasher.write_u8(of as u8);
    for byte in name.bytes() {
        hasher.write_u8(byte.to_ascii_lowercase());
    }
    hasher.finish()
}

/// The rules of one or more stylesheets, summed by the name they are filed under. `None` holds
/// the rules tried on every element.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct RuleCosts(BTreeMap<Option<NameHash>, Shape>);

impl RuleCosts {
    /// Files one selector.
    pub(super) fn file(&mut self, name: Option<NameHash>, mut selector: Shape) {
        selector.fixed(RULE);
        self.0.entry(name).or_default().plus(&selector);
    }

    /// Adds the rules of another sheet.
    pub(super) fn add(&mut self, other: &Self) {
        for (name, shape) in &other.0 {
            self.0.entry(*name).or_default().plus(shape);
        }
    }

    /// Takes the rules of another sheet away again.
    pub(super) fn take(&mut self, other: &Self) {
        for (name, shape) in &other.0 {
            if let Some(slot) = self.0.get_mut(name) {
                slot.minus(shape);
            }
        }
        self.0.retain(|_, shape| *shape != Shape::default());
    }

    /// The estimate for `page`, in nanoseconds on the machine the constants were measured on.
    pub(super) fn estimate(&self, page: &PageShape) -> u64 {
        sum(self.0.iter().map(|(name, shape)| {
            let tried = name.map_or(page.all, |name| {
                page.names.get(&name).copied().unwrap_or_default()
            });
            // A `:has(` left of a combinator is only reached from an element the rule is tried on.
            if tried.elements == 0 {
                0
            } else {
                shape.cost(tried, page)
            }
        }))
    }
}

/// What the estimate needs to know about a document.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct PageShape {
    all: Tried,
    /// The most children any one parent has.
    siblings: u64,
    depth: u64,
    /// The elements that carry each tag, class and id.
    names: HashMap<NameHash, Tried>,
}

impl PageShape {
    /// Walks the tree and counts.
    pub(super) fn of(doc: &BaseDocument) -> Self {
        let mut page = Self::default();
        let mut stack = vec![(doc.root_node().id, 0_u64, 1_u64)];
        while let Some((id, depth, siblings)) = stack.pop() {
            let Some(node) = doc.get_node(id) else {
                continue;
            };
            page.depth = page.depth.max(depth);
            let children = u64::try_from(node.children.len()).unwrap_or(u64::MAX);
            page.siblings = page.siblings.max(children);
            stack.extend(
                node.children
                    .iter()
                    .map(|child| (*child, depth + 1, children)),
            );
            let Some(element) = node.element_data() else {
                continue;
            };
            page.all.add(siblings);
            page.count(NameOf::Tag, &element.name.local, siblings);
            if let Some(id) = node.attr(local_name!("id")) {
                page.count(NameOf::Id, id, siblings);
            }
            for class in node
                .attr(local_name!("class"))
                .unwrap_or_default()
                .split_ascii_whitespace()
            {
                page.count(NameOf::Class, class, siblings);
            }
        }
        page
    }

    fn count(&mut self, of: NameOf, name: &str, siblings: u64) {
        self.names
            .entry(name_hash(of, name))
            .or_default()
            .add(siblings);
    }
}
