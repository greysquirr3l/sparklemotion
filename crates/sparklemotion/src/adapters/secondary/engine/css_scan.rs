//! Measures stylesheet text against the limits before Stylo sees it, and finds what to rewrite.
//!
//! Two passes, both linear in the size of the sheet:
//!
//! - A measuring pass that is not a CSS parser. It tracks just enough (comments, strings,
//!   `url(...)`, braces, escapes) to count the size of the sheet, how deeply blocks nest and how
//!   many there are, how many tokens one selector has, and how costly the selectors will be for
//!   the cascade (see [`selector_work`](super::selector_work)). A selector token is an
//!   identifier run, one of `. # : * [...]`, a combinator (`> + ~ |`), or a run of whitespace
//!   between two operands (the descendant combinator). The text before a `{` is measured, and a
//!   comma outside parentheses starts a new selector, so `a, b, c` is three small selectors.
//!   Declarations end in `;` or `}` and are never measured. Inputs this pass does not understand
//!   degrade to over- or under-counting, never to a panic: the engine's real parser still runs
//!   afterwards and drops what it cannot read.
//! - A token walk on the `cssparser` tokenizer ([`css_tokens`](super::css_tokens)) that finds
//!   the numbers too large for float layout and the `@import` rules Blitz would panic on. Only
//!   those tokens are edited.

use blitz_traits::net::Url;

use super::css_tokens::{Import, walk};
use super::edit::Edit;
use super::limits::{Exceeded, LimitKind, Limits, widen};
use super::selector_work::SelectorWork;

/// `@import` targets kept per sheet. The loader's request budget is the real bound; this keeps
/// the report small for a sheet that is nothing but imports.
const MAX_IMPORTS_PER_SHEET: usize = 256;

/// Refused targets named in a report. The edits that remove them are not capped.
const MAX_REFUSED_NAMED: usize = 16;

/// Replaces `@import` in a rule Blitz cannot load. It is an unknown at-rule, which the CSS
/// parser skips up to its `;`.
const REFUSED_AT_RULE: &str = "@sparklemotion-x";

/// What a clean scan found.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct CssReport {
    /// `@import` targets, with CSS escapes decoded (not yet resolved against the sheet URL).
    pub(super) imports: Vec<String>,
    /// Edits that clamp numbers too large for float layout and turn every `@import` Blitz would
    /// panic on into an unknown at-rule. Sorted, not overlapping.
    pub(super) edits: Vec<Edit>,
    /// The first targets that were refused, for the error report.
    pub(super) refused: Vec<String>,
    /// How much cascade work the selectors of this sheet add, by shape (see
    /// [`selector_work`](super::selector_work)).
    pub(super) selector_work: SelectorWork,
}

/// Measures `css` against the stylesheet limits. `base` is the URL `@import` targets resolve
/// against; a target that is empty or does not resolve is refused, because Blitz panics on it.
pub(super) fn scan_css(css: &str, limits: &Limits, base: &Url) -> Result<CssReport, Exceeded> {
    scan(css, limits, Some(base))
}

/// Measures `css` that holds declarations (a `style` attribute value): numbers are clamped and
/// there is no `@import` to look for.
pub(super) fn scan_declarations(css: &str, limits: &Limits) -> Result<CssReport, Exceeded> {
    scan(css, limits, None)
}

fn scan(css: &str, limits: &Limits, base: Option<&Url>) -> Result<CssReport, Exceeded> {
    limits.check(LimitKind::StylesheetBytes, widen(css.len()))?;
    let mut report = Scanner::new(css.as_bytes(), *limits).run()?;
    let found = walk(css, base.is_some())?;
    // A length too large for float layout makes Parley abort while it breaks a line, so the
    // number is clamped to what the layout engine can carry. The edits do not overlap: a number
    // is not an `@import` keyword.
    report.edits = found.numbers;
    report.selector_work = SelectorWork {
        tokens: report.selector_work.tokens,
        rules: super::rule_reader::read(css),
        ..found.work
    };
    if let Some(base) = base {
        for import in found.imports {
            note_import(import, base, &mut report);
        }
        report.edits.sort_by_key(|e| e.start);
    }
    Ok(report)
}

/// True when Blitz can resolve `target` against `base`.
fn target_resolves(target: &str, base: &Url) -> bool {
    let target = target.trim();
    !target.is_empty() && base.join(target).is_ok()
}

fn note_import(import: Import, base: &Url, report: &mut CssReport) {
    let Some(target) = import.target else { return };
    if target_resolves(&target, base) {
        if report.imports.len() < MAX_IMPORTS_PER_SHEET {
            report.imports.push(target);
        }
        return;
    }
    report.edits.push(Edit::fixed(
        import.keyword.0,
        import.keyword.1,
        REFUSED_AT_RULE,
    ));
    if report.refused.len() < MAX_REFUSED_NAMED {
        report.refused.push(target);
    }
}

struct Scanner<'a> {
    bytes: &'a [u8],
    at: usize,
    limits: Limits,
    depth: usize,
    rules: usize,
    /// Tokens in the selector being read.
    tokens: usize,
    edge: Edge,
    in_ident: bool,
    ident_start: usize,
    parens: usize,
    /// The prelude is an at-rule; it is not a selector and is not measured.
    at_rule: bool,
    /// Tokens of the selectors before a comma in the prelude being read. They count once a `{`
    /// shows the prelude was a selector list, and not when a `;` or `}` shows it was a
    /// declaration (`font-family: a, b`).
    pending_tokens: u64,
    /// Tokens of every selector read so far.
    selector_tokens: u64,
}

/// What the selector read so far ends with, which decides whether whitespace is a combinator.
#[derive(Debug, Clone, Copy)]
enum Edge {
    /// Nothing yet, or just after a combinator, a comma or `(`.
    Open,
    /// Just after an operand.
    Operand,
    /// After an operand and some whitespace: the next operand is a descendant.
    OperandSpace,
}

const fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b >= 0x80
}

impl<'a> Scanner<'a> {
    const fn new(bytes: &'a [u8], limits: Limits) -> Self {
        Self {
            bytes,
            at: 0,
            limits,
            depth: 0,
            rules: 0,
            tokens: 0,
            edge: Edge::Open,
            in_ident: false,
            ident_start: 0,
            parens: 0,
            at_rule: false,
            pending_tokens: 0,
            selector_tokens: 0,
        }
    }

    fn peek(&self, ahead: usize) -> Option<u8> {
        self.bytes.get(self.at.saturating_add(ahead)).copied()
    }

    fn run(mut self) -> Result<CssReport, Exceeded> {
        while let Some(c) = self.peek(0) {
            if !is_ident(c) && c != b'\\' {
                self.in_ident = false;
            }
            match c {
                b'/' if self.peek(1) == Some(b'*') => {
                    self.skip_comment();
                    self.whitespace();
                }
                b'"' | b'\'' => {
                    self.skip_string(c);
                    self.token();
                }
                b'{' => {
                    self.open()?;
                    self.at += 1;
                }
                b'}' => {
                    self.depth = self.depth.saturating_sub(1);
                    self.reset_prelude();
                    self.at += 1;
                }
                b';' => {
                    self.reset_prelude();
                    self.at += 1;
                }
                b'@' if self.tokens == 0 && !self.at_rule => {
                    self.at_rule = true;
                    self.skip_at_keyword();
                }
                b'(' => {
                    self.open_paren();
                }
                b')' => {
                    self.parens = self.parens.saturating_sub(1);
                    self.edge = Edge::Operand;
                    self.at += 1;
                }
                b',' => {
                    if self.parens == 0 {
                        self.pending_tokens =
                            self.pending_tokens.saturating_add(widen(self.tokens));
                        self.tokens = 0;
                        self.edge = Edge::Open;
                    }
                    self.at += 1;
                }
                b'[' => {
                    self.token();
                    self.skip_brackets();
                }
                b'>' | b'+' | b'~' | b'|' => {
                    self.tokens = self.tokens.saturating_add(1);
                    self.edge = Edge::Open;
                    self.at += 1;
                }
                b'.' | b'#' | b':' | b'*' => {
                    self.token();
                    self.at += 1;
                }
                b'\\' => {
                    self.ident_byte();
                    self.at += 2;
                }
                c if is_ident(c) => {
                    self.ident_byte();
                    self.at += 1;
                }
                c if c.is_ascii_whitespace() => {
                    self.whitespace();
                    self.at += 1;
                }
                _ => self.at += 1,
            }
        }
        Ok(CssReport {
            selector_work: SelectorWork {
                tokens: self.selector_tokens,
                ..SelectorWork::default()
            },
            ..CssReport::default()
        })
    }

    /// An operand token: counts the descendant combinator before it when whitespace separated
    /// it from the previous operand.
    const fn token(&mut self) {
        if matches!(self.edge, Edge::OperandSpace) {
            self.tokens = self.tokens.saturating_add(1);
        }
        self.tokens = self.tokens.saturating_add(1);
        self.edge = Edge::Operand;
    }

    const fn whitespace(&mut self) {
        if matches!(self.edge, Edge::Operand) {
            self.edge = Edge::OperandSpace;
        }
    }

    const fn ident_byte(&mut self) {
        if !self.in_ident {
            self.token();
            self.ident_start = self.at;
            self.in_ident = true;
        }
    }

    const fn reset_prelude(&mut self) {
        self.tokens = 0;
        self.edge = Edge::Open;
        self.in_ident = false;
        self.parens = 0;
        self.at_rule = false;
        self.pending_tokens = 0;
    }

    fn open(&mut self) -> Result<(), Exceeded> {
        if !self.at_rule {
            self.limits
                .check(LimitKind::SelectorComplexity, widen(self.tokens))?;
            self.selector_tokens = self
                .selector_tokens
                .saturating_add(self.pending_tokens)
                .saturating_add(widen(self.tokens));
        }
        self.depth = self.depth.saturating_add(1);
        self.limits
            .check(LimitKind::CssNestingDepth, widen(self.depth))?;
        self.rules = self.rules.saturating_add(1);
        self.limits.check(LimitKind::CssRules, widen(self.rules))?;
        self.reset_prelude();
        Ok(())
    }

    fn skip_comment(&mut self) {
        self.at += 2;
        while let Some(c) = self.peek(0) {
            if c == b'*' && self.peek(1) == Some(b'/') {
                self.at += 2;
                return;
            }
            self.at += 1;
        }
    }

    /// Skips a quoted string starting at the opening quote. An unescaped newline ends it, as
    /// in CSS.
    fn skip_string(&mut self, quote: u8) {
        self.at += 1;
        while let Some(c) = self.peek(0) {
            match c {
                b'\\' => self.at += 2,
                b'\n' => return,
                c if c == quote => {
                    self.at += 1;
                    return;
                }
                _ => self.at += 1,
            }
        }
    }

    fn skip_brackets(&mut self) {
        self.at += 1;
        while let Some(c) = self.peek(0) {
            match c {
                b']' => {
                    self.at += 1;
                    return;
                }
                b'"' | b'\'' => self.skip_string(c),
                b'\\' => self.at += 2,
                _ => self.at += 1,
            }
        }
    }

    fn open_paren(&mut self) {
        // The loop already cleared `in_ident` for this byte; the identifier just before it ends
        // exactly here.
        let is_url = self
            .bytes
            .get(self.ident_start..self.at)
            .is_some_and(|word| word.eq_ignore_ascii_case(b"url"));
        self.parens = self.parens.saturating_add(1);
        self.at += 1;
        if is_url {
            self.skip_spaces();
            if !matches!(self.peek(0), Some(b'"' | b'\'')) {
                self.skip_raw_url();
            }
        }
    }

    fn skip_spaces(&mut self) {
        while self.peek(0).is_some_and(|c| c.is_ascii_whitespace()) {
            self.at += 1;
        }
    }

    /// Skips an unquoted `url(...)` body. `;`, `{` and `}` inside it are not syntax.
    fn skip_raw_url(&mut self) {
        while let Some(c) = self.peek(0) {
            match c {
                b')' => return,
                b'\\' => self.at += 2,
                _ => self.at += 1,
            }
        }
    }

    /// Skips `@` and the name after it.
    fn skip_at_keyword(&mut self) {
        self.at += 1;
        while self.peek(0).is_some_and(is_ident) {
            self.at += 1;
        }
    }
}

/// The cascade work of the selectors in `css`. Text that crosses a limit counts as nothing,
/// because it is refused before it is stored.
pub(super) fn selector_work_of(css: &str, limits: &Limits) -> SelectorWork {
    scan_declarations(css, limits).map_or_else(|_| SelectorWork::default(), |r| r.selector_work)
}
