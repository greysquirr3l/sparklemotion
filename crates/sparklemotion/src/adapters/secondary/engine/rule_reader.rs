//! Reads the selectors of a stylesheet into [`RuleCosts`].
//!
//! The reader follows the tokens and not the grammar, so it also reads selectors Stylo drops.
//! It must never miss one Stylo keeps: a pseudo-class it does not know is charged as one that
//! looks at a neighbour, the dearest a pseudo-class without an argument can be.

use cssparser::{ParseError, Parser, Token};

use super::rule_cost::{
    Combinator, LOOKUP, NameHash, NameOf, PART, Reach, RuleCosts, Shape, name_hash,
};

/// Pseudo-classes that read the element's own state.
const STATE: &[&str] = &[
    "active",
    "any-link",
    "autofill",
    "checked",
    "default",
    "defined",
    "disabled",
    "enabled",
    "focus",
    "focus-visible",
    "focus-within",
    "fullscreen",
    "hover",
    "in-range",
    "indeterminate",
    "invalid",
    "link",
    "modal",
    "open",
    "optional",
    "out-of-range",
    "placeholder-shown",
    "popover-open",
    "read-only",
    "read-write",
    "required",
    "root",
    "scope",
    "target",
    "user-invalid",
    "user-valid",
    "valid",
    "visited",
    // The one-colon spelling of four pseudo-elements.
    "after",
    "before",
    "first-letter",
    "first-line",
];

/// Pseudo-classes answered from a table of positions, or by a short look at the children.
const LOOKED_UP: &[&str] = &[
    "empty",
    "first-of-type",
    "last-of-type",
    "only-of-type",
    "nth-child",
    "nth-last-child",
    "nth-of-type",
    "nth-last-of-type",
    "lang",
    "dir",
];

/// Functions that try a list of selectors on the element itself.
const LISTS: &[&str] = &[
    "is",
    "where",
    "not",
    "matches",
    "any",
    "host",
    "host-context",
    "slotted",
];

/// At-rules whose block holds no style rules.
const NO_RULES: &[&str] = &[
    "counter-style",
    "font-face",
    "font-feature-values",
    "font-palette-values",
    "page",
    "position-try",
    "property",
    "view-transition",
];

fn is_any(name: &str, list: &[&str]) -> bool {
    list.iter().any(|item| name.eq_ignore_ascii_case(item))
}

/// Reads `css`. Blocks nest no deeper here than the walk that runs before this one allows.
pub(super) fn read(css: &str) -> RuleCosts {
    let mut costs = RuleCosts::default();
    rules(&mut Parser::new(css), None, &mut costs);
    costs
}

/// Reads a list of rules: a sheet, the block of a conditional at-rule, or the block of a style
/// rule, whose selectors `parent` sums.
fn rules(parser: &mut Parser<'_>, parent: Option<&Shape>, costs: &mut RuleCosts) {
    loop {
        let mut list = SelectorList::new(parent);
        // The name of the at-rule this prelude belongs to.
        let mut at_rule: Option<String> = None;
        loop {
            let Ok(token) = parser.next_including_whitespace_and_comments().cloned() else {
                return;
            };
            match &token {
                Token::Semicolon => break,
                Token::AtKeyword(name) => at_rule = Some(name.to_ascii_lowercase()),
                Token::CurlyBracketBlock => {
                    let holds_rules = at_rule
                        .as_deref()
                        .is_none_or(|name| !name.ends_with("keyframes") && !is_any(name, NO_RULES));
                    let own = at_rule.is_none().then(|| list.finish(costs));
                    if holds_rules {
                        let read = parser.parse_nested_block(|inner| {
                            rules(inner, own.as_ref().or(parent), costs);
                            Ok::<(), ParseError<()>>(())
                        });
                        if read.is_err() {
                            return;
                        }
                    }
                    break;
                }
                _ if at_rule.is_none() => list.token(parser, &token),
                _ => {}
            }
        }
    }
}

/// One complex selector as it is read.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a separate fact about the text read so far, and any mix of them occurs"
)]
#[derive(Debug, Default, Clone)]
struct Selector {
    shape: Shape,
    /// The best name of the last compound, which is what Stylo files the rule under.
    name: Option<(NameOf, NameHash)>,
    /// Something was read, so whitespace before the next part is a combinator.
    started: bool,
    space: bool,
    /// A combinator was read last, so whitespace after it is not one more.
    joined: bool,
    /// The combinator a relative selector starts with.
    lead: Option<Combinator>,
    /// A descendant or child combinator joins two of its compounds.
    descends: bool,
    /// A `~` joins two of its compounds.
    walks: bool,
    /// It has a `&`.
    nests: bool,
}

impl Selector {
    /// Reads the start of a simple selector.
    fn part(&mut self) {
        if self.space && self.started && !self.joined {
            self.combinator(Combinator::Descendant);
        }
        self.space = false;
        self.joined = false;
        self.started = true;
        self.shape.fixed(PART);
    }

    fn combinator(&mut self, combinator: Combinator) {
        self.space = false;
        self.joined = true;
        if !self.started {
            self.lead = Some(combinator);
            return;
        }
        self.descends |= matches!(combinator, Combinator::Descendant | Combinator::Child);
        self.walks |= combinator == Combinator::Later;
        self.name = None;
        self.shape.combinator(combinator);
    }

    fn named(&mut self, of: NameOf, name: &str) {
        if self.name.is_none_or(|(best, _)| of > best) {
            self.name = Some((of, name_hash(of, name)));
        }
    }

    /// Where a `:has(` with this selector in it looks.
    const fn reach(&self) -> Reach {
        match (self.lead, self.descends) {
            (Some(Combinator::Later | Combinator::Next), true) => Reach::SiblingSubtrees,
            (Some(Combinator::Later), false) => Reach::Siblings,
            (Some(Combinator::Next), false) if self.walks => Reach::Siblings,
            (Some(Combinator::Next), false) => Reach::Next,
            (Some(Combinator::Child), false) => Reach::Children,
            _ => Reach::Subtree,
        }
    }
}

/// A comma-separated list as it is read.
struct SelectorList<'a> {
    parent: Option<&'a Shape>,
    done: Vec<Selector>,
    current: Selector,
    /// Colons right before this token.
    colons: u8,
    /// A dot right before this token.
    dot: bool,
}

impl<'a> SelectorList<'a> {
    fn new(parent: Option<&'a Shape>) -> Self {
        Self {
            parent,
            done: Vec::new(),
            current: Selector::default(),
            colons: 0,
            dot: false,
        }
    }

    fn token(&mut self, parser: &mut Parser<'_>, token: &Token<'_>) {
        let colons = std::mem::take(&mut self.colons);
        let dot = std::mem::take(&mut self.dot);
        match token {
            Token::WhiteSpace(_) => self.current.space = true,
            Token::Comma => self.done.push(std::mem::take(&mut self.current)),
            Token::Colon => {
                if colons == 0 {
                    self.current.part();
                }
                self.colons = colons.saturating_add(1);
            }
            Token::Ident(name) if colons == 1 => self.pseudo(name),
            Token::Ident(name) if dot => self.current.named(NameOf::Class, name),
            Token::Ident(name) if colons == 0 => {
                self.current.part();
                self.current.named(NameOf::Tag, name);
            }
            Token::IDHash(name) | Token::Hash(name) => {
                self.current.part();
                self.current.named(NameOf::Id, name);
            }
            Token::SquareBracketBlock => {
                self.current.part();
                self.current.shape.fixed(LOOKUP);
            }
            Token::Function(name) if colons > 0 => self.function(parser, name),
            Token::Delim('.') => {
                self.current.part();
                self.dot = true;
            }
            Token::Delim('*') => self.current.part(),
            Token::Delim('&') => {
                self.current.part();
                self.current.nests = true;
                if let Some(parent) = self.parent {
                    self.current.shape.plus(parent);
                }
            }
            Token::Delim('>') => self.current.combinator(Combinator::Child),
            Token::Delim('+') => self.current.combinator(Combinator::Next),
            Token::Delim('~') => self.current.combinator(Combinator::Later),
            _ => {}
        }
    }

    fn pseudo(&mut self, name: &str) {
        let shape = &mut self.current.shape;
        if is_any(name, LOOKED_UP) {
            shape.fixed(LOOKUP);
        } else if name.eq_ignore_ascii_case("only-child") {
            shape.neighbours(2);
        } else if !is_any(name, STATE) && !name.starts_with('-') {
            shape.neighbours(1);
        }
    }

    fn function(&mut self, parser: &mut Parser<'_>, name: &str) {
        let nth = name
            .get(..4)
            .is_some_and(|head| head.eq_ignore_ascii_case("nth-"));
        let has = name.eq_ignore_ascii_case("has");
        if !has && !is_any(name, LISTS) {
            self.pseudo(name);
        }
        let mut list = SelectorList::new(self.parent);
        let read = parser.parse_nested_block(|inner| {
            // `2n+1` is an expression. A selector list can follow it after `of`.
            let mut reading = !nth;
            while let Ok(token) = inner.next_including_whitespace_and_comments().cloned() {
                if reading {
                    list.token(inner, &token);
                } else {
                    reading =
                        matches!(&token, Token::Ident(word) if word.eq_ignore_ascii_case("of"));
                }
            }
            Ok::<(), ParseError<()>>(())
        });
        if read.is_err() {
            return;
        }
        for selector in list.selectors() {
            // An argument that is not a selector (`:lang(en)`) reads as a cheap one.
            if has {
                let reach = selector.reach();
                self.current.shape.has(reach, selector.shape);
            } else if nth {
                // The position is counted among the siblings that match.
                self.current.shape.has(Reach::Children, selector.shape);
            } else {
                self.current.shape.plus(&selector.shape);
            }
            self.current.nests |= selector.nests;
        }
    }

    fn selectors(self) -> impl Iterator<Item = Selector> {
        self.done
            .into_iter()
            .chain([self.current])
            .filter(|selector| selector.started)
    }

    /// Files every selector of a style rule and returns their sum, which is what `&` costs in
    /// the rules nested in it.
    fn finish(self, costs: &mut RuleCosts) -> Shape {
        let mut all = Shape::default();
        let parent = self.parent;
        for mut selector in self.selectors() {
            if let Some(parent) = parent
                && !selector.nests
            {
                // `.b` nested in `.a` is `.a .b`, and `> .b` is `.a > .b`.
                let mut whole = parent.clone();
                whole.combinator(selector.lead.unwrap_or(Combinator::Descendant));
                whole.plus(&selector.shape);
                selector.shape = whole;
            }
            all.plus(&selector.shape);
            costs.file(selector.name.map(|(_, hash)| hash), selector.shape);
        }
        all
    }
}
