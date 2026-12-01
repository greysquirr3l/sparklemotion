//! A single linear pass over stylesheet text that enforces limits before Stylo sees it.
//!
//! This is not a CSS parser. It tracks just enough (comments, strings, `url(...)`, braces,
//! escapes) to measure four things in O(n) time with no allocation proportional to the input:
//!
//! - the size of the sheet,
//! - how deeply blocks nest and how many there are,
//! - how many tokens one selector has, and
//! - which `@import` targets the sheet names, so the loader can bound the import chain.
//!
//! A selector token is an identifier run, one of `. # : * [...]`, a combinator (`> + ~ |`), or
//! a run of whitespace between two operands (the descendant combinator). The text before a
//! `{` is measured, and a comma outside parentheses starts a new selector, so `a, b, c` is
//! three small selectors, not one big one. Declarations end in `;` or `}` and are never
//! measured, so a long value cannot trip the selector limit.
//!
//! Inputs this does not understand degrade to over- or under-counting, never to a panic: the
//! engine's real parser still runs afterwards and drops what it cannot read.

use blitz_traits::net::Url;

use super::css_lengths::clamp_css_lengths;
use super::edit::Edit;
use super::limits::{Exceeded, LimitKind, Limits, widen};

/// `@import` targets kept per sheet. The loader's request budget is the real bound; this keeps
/// the report small for a sheet that is nothing but imports.
const MAX_IMPORTS_PER_SHEET: usize = 256;

/// Refused targets named in a report. The edits that remove them are not capped.
const MAX_REFUSED_NAMED: usize = 16;

/// Replaces `@import` in a rule Blitz cannot load. It is an unknown at-rule, which the CSS
/// parser skips up to its `;`.
const REFUSED_AT_RULE: &str = "@ohmy-x";

/// What a clean scan found.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct CssReport {
    /// `@import` targets as written (not yet resolved against the sheet URL).
    pub(super) imports: Vec<String>,
    /// Edits that turn every `@import` Blitz would panic on into an unknown at-rule.
    pub(super) edits: Vec<Edit>,
    /// The first targets that were refused, as written, for the error report.
    pub(super) refused: Vec<String>,
}

/// Measures `css` against the stylesheet limits. `base` is the URL `@import` targets resolve
/// against; a target that is empty or does not resolve is refused, because Blitz panics on it.
pub(super) fn scan_css(css: &str, limits: &Limits, base: &Url) -> Result<CssReport, Exceeded> {
    limits.check(LimitKind::StylesheetBytes, widen(css.len()))?;
    let mut report = Scanner::new(css.as_bytes(), *limits, base).run()?;
    // A length too large for float layout makes Parley abort while it breaks a line, so the
    // number is clamped to what the layout engine can carry. The edits do not overlap: the
    // clamp only rewrites numbers, and the `@import` edit only rewrites the rule's name.
    report.edits.extend(clamp_css_lengths(css));
    report.edits.sort_by_key(|e| e.start);
    Ok(report)
}

/// Decodes CSS escapes (`\2f`, `\/`), which the CSS parser applies before Blitz resolves a URL.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let mut code = 0_u32;
        let mut digits = 0;
        while digits < 6
            && let Some(d) = chars.peek().and_then(|d| d.to_digit(16))
        {
            code = code * 16 + d;
            digits += 1;
            chars.next();
        }
        if digits > 0 {
            if chars.peek().is_some_and(char::is_ascii_whitespace) {
                chars.next();
            }
            out.push(
                char::from_u32(code)
                    .filter(|c| *c != '\0')
                    .unwrap_or('\u{fffd}'),
            );
        } else if let Some(next) = chars.next()
            && next != '\n'
        {
            out.push(next);
        }
    }
    out
}

/// True when Blitz can resolve `target` against `base`.
fn target_resolves(target: &str, base: &Url) -> bool {
    let target = unescape(target);
    let target = target.trim();
    !target.is_empty() && base.join(target).is_ok()
}

struct Scanner<'a> {
    bytes: &'a [u8],
    base: &'a Url,
    at: usize,
    limits: Limits,
    depth: usize,
    rules: usize,
    report: CssReport,
    /// Tokens in the selector being read.
    tokens: usize,
    edge: Edge,
    in_ident: bool,
    ident_start: usize,
    parens: usize,
    /// The prelude is an at-rule; it is not a selector and is not measured.
    at_rule: bool,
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
    fn new(bytes: &'a [u8], limits: Limits, base: &'a Url) -> Self {
        Self {
            bytes,
            base,
            at: 0,
            limits,
            depth: 0,
            rules: 0,
            report: CssReport::default(),
            tokens: 0,
            edge: Edge::Open,
            in_ident: false,
            ident_start: 0,
            parens: 0,
            at_rule: false,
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
                    self.read_at_rule();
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
        Ok(self.report)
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
    }

    fn open(&mut self) -> Result<(), Exceeded> {
        if !self.at_rule {
            self.limits
                .check(LimitKind::SelectorComplexity, widen(self.tokens))?;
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
        // The loop already cleared `in_ident` for this byte; the identifier just before it is
        // `url` only when it ends exactly here.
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

    /// Reads the name after `@` and, for `@import`, the target after it.
    fn read_at_rule(&mut self) {
        let at_sign = self.at;
        self.at += 1;
        let start = self.at;
        while self.peek(0).is_some_and(is_ident) {
            self.at += 1;
        }
        let is_import = self
            .bytes
            .get(start..self.at)
            .is_some_and(|name| name.eq_ignore_ascii_case(b"import"));
        if is_import {
            self.skip_trivia();
            self.read_import_target(at_sign);
        }
    }

    /// Skips whitespace and comments.
    fn skip_trivia(&mut self) {
        loop {
            self.skip_spaces();
            if self.peek(0) == Some(b'/') && self.peek(1) == Some(b'*') {
                self.skip_comment();
            } else {
                return;
            }
        }
    }

    fn read_import_target(&mut self, at_sign: usize) {
        let Some(first) = self.peek(0) else { return };
        let target = match first {
            b'"' | b'\'' => self.read_quoted(first),
            b'u' | b'U' => {
                let is_url = self
                    .bytes
                    .get(self.at..self.at.saturating_add(4))
                    .is_some_and(|word| word.eq_ignore_ascii_case(b"url("));
                if !is_url {
                    return;
                }
                self.at += 4;
                self.skip_spaces();
                match self.peek(0) {
                    Some(q @ (b'"' | b'\'')) => self.read_quoted(q),
                    _ => self.read_raw_url(),
                }
            }
            _ => None,
        };
        let Some(target) = target else { return };
        if !target_resolves(&target, self.base) {
            self.report.edits.push(Edit {
                start: at_sign,
                end: at_sign + "@import".len(),
                with: REFUSED_AT_RULE,
            });
            if self.report.refused.len() < MAX_REFUSED_NAMED {
                self.report.refused.push(target);
            }
        } else if self.report.imports.len() < MAX_IMPORTS_PER_SHEET {
            self.report.imports.push(target);
        }
    }

    fn read_quoted(&mut self, quote: u8) -> Option<String> {
        self.at += 1;
        let start = self.at;
        while let Some(c) = self.peek(0) {
            match c {
                b'\\' => self.at += 2,
                b'\n' => return None,
                c if c == quote => {
                    let text = self.slice(start, self.at);
                    self.at += 1;
                    return text;
                }
                _ => self.at += 1,
            }
        }
        None
    }

    fn read_raw_url(&mut self) -> Option<String> {
        let start = self.at;
        self.skip_raw_url();
        let text = self.slice(start, self.at)?;
        Some(text.trim().to_owned())
    }

    fn slice(&self, from: usize, to: usize) -> Option<String> {
        self.bytes
            .get(from..to)
            .map(|b| String::from_utf8_lossy(b).into_owned())
    }
}
