//! A token walk over CSS text, on the `cssparser` tokenizer Stylo itself uses.
//!
//! The rewriting passes (the number clamp and the `@import` cut) must change only the token
//! they mean to change. A byte scan cannot promise that: the digits of `#9e9e9e`, `U+1E9E`,
//! `.col-99999999` and `@keyframes k1e99` look like numbers and are not. Tokenising with the
//! parser Stylo uses means Sparklemotion and Stylo agree on where each token starts and ends, so an edit
//! is the byte span of a genuine `Number`, `Percentage` or `Dimension` token, or of an
//! `@import` keyword, and nothing else. Source text is never re-serialised: every edit is a
//! byte range in the original.
//!
//! The one thing the tokenizer does not decide is `unicode-range`: `U+1E9E` is an identifier
//! followed by a number and a unit, and only the `unicode-range` grammar says it is one token.
//! The walk recognises `u+` followed by a hex digit or `?` and leaves the whole range alone.
//!
//! The same walk reads the shape of every selector (`~` and `:has(`)
//! for the cascade-cost estimate in [`selector_work`](super::selector_work). It reads names
//! from tokens, so `:\68 as(` is `:has(` here as it is to Stylo.
//!
//! The walk recurses once per nested block, to a fixed depth. A document nested deeper is
//! refused with [`LimitKind::CssNestingDepth`], so hostile input cannot overflow the stack here.

use cssparser::{ParseError, Parser, Token};

use super::edit::Edit;
use super::limits::{Exceeded, LimitKind, widen};
use super::selector_work::{SelectorShape, SelectorWork};

/// A bound on the magnitude of a number, and the text a number over it is replaced with.
#[derive(Debug, Clone, Copy)]
pub(super) struct Bound {
    pub(super) max: f64,
    pub(super) text: &'static str,
}

/// Pixels, unitless numbers, and every unit that is not a length. Blink and Firefox cap layout
/// magnitudes around 2^25 px, which is far below the `f32` ceiling where the arithmetic in
/// Parley starts to overflow.
pub(super) const PIXELS: Bound = Bound {
    max: 2_097_152.0,
    text: "2097152",
};

/// `pt` and `mm`, which are 1.3 and 3.8 px.
const SMALL_UNITS: Bound = Bound {
    max: 524_288.0,
    text: "524288",
};

/// `in`, which is 96 px.
const INCHES: Bound = Bound {
    max: 21_845.0,
    text: "21845",
};

/// Units that are worth up to about 40 px: `cm`, `pc`, the font-relative units at a font of
/// 16 px, the viewport and container units at a viewport of 4 000 px, and `%` of a container
/// that wide. The number must be small enough that its product with the unit still fits.
pub(super) const RELATIVE: Bound = Bound {
    max: 52_428.0,
    text: "52428",
};

/// The bound for a number that carries `unit`, which is empty for a unitless number and `%`
/// for a percentage. A length written in a relative unit is not bounded by its number alone
/// (`33554428em` is 5e8 px at the default font), so the number is held to what keeps the
/// length in the range that the pixel bound allows.
pub(super) fn bound_for(unit: &str) -> Bound {
    const RELATIVE_UNITS: &[&str] = &[
        "%", "cm", "pc", "em", "rem", "ex", "rex", "ch", "rch", "cap", "rcap", "ic", "ric", "lh",
        "rlh", "vw", "vh", "vi", "vb", "vmin", "vmax", "svw", "svh", "svi", "svb", "svmin",
        "svmax", "lvw", "lvh", "lvi", "lvb", "lvmin", "lvmax", "dvw", "dvh", "dvi", "dvb", "dvmin",
        "dvmax", "cqw", "cqh", "cqi", "cqb", "cqmin", "cqmax",
    ];
    let is = |list: &[&str]| list.iter().any(|u| unit.eq_ignore_ascii_case(u));
    if is(RELATIVE_UNITS) {
        RELATIVE
    } else if is(&["in"]) {
        INCHES
    } else if is(&["pt", "mm"]) {
        SMALL_UNITS
    } else {
        PIXELS
    }
}

/// Blocks (`{`, `(`, `[`, a function) nested deeper than this are refused. No real stylesheet
/// comes close; `calc()` seldom nests past four.
pub(super) const MAX_BLOCK_DEPTH: usize = 64;

/// An `@import` keyword and what follows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Import {
    /// The span of the whole `@import` token, escapes included.
    pub(super) keyword: (usize, usize),
    /// The target, with CSS escapes already decoded, when the rule names one by string or
    /// `url(...)`.
    pub(super) target: Option<String>,
}

/// What the walk found.
#[derive(Debug, Default)]
pub(super) struct Walk {
    /// Edits that clamp over-large numbers, in source order.
    pub(super) numbers: Vec<Edit>,
    /// Every `@import`, in source order.
    pub(super) imports: Vec<Import>,
    /// The summed cost of the selectors by shape (see [`selector_work`](super::selector_work)).
    /// The token count is the measuring pass's to fill in, not this walk's.
    pub(super) work: SelectorWork,
}

struct Context {
    walk: Walk,
    /// Tokens that start before this offset belong to a `unicode-range` and are not edited.
    range_end: usize,
    failure: Option<Exceeded>,
    /// When false the imports are not collected: a `style` attribute holds declarations.
    imports: bool,
    /// The selector being read.
    shape: SelectorShape,
}

/// What the tokens of one block are.
#[derive(Debug, Clone, Copy)]
struct Frame {
    /// Reads like a selector: a `+` or `~` here is a sibling combinator.
    selector: bool,
    /// Inside a `:has(`, where a sibling combinator is a relative selector.
    in_has: bool,
    /// Rule level: the top of the text, or the inside of a `{}` block. A `{` ends a prelude.
    rules: bool,
}

/// Walks `css` and returns the number edits and the `@import` rules. With `imports` false the
/// `@import` rules are not looked for.
///
/// # Errors
///
/// Returns the crossing when blocks nest past [`MAX_BLOCK_DEPTH`].
pub(super) fn walk(css: &str, imports: bool) -> Result<Walk, Exceeded> {
    let mut parser = Parser::new(css);
    let mut context = Context {
        walk: Walk::default(),
        range_end: 0,
        failure: None,
        imports,
        shape: SelectorShape::default(),
    };
    let top = Frame {
        selector: true,
        in_has: false,
        rules: true,
    };
    tokens(css, &mut parser, &mut context, 0, top);
    match context.failure {
        Some(exceeded) => Err(exceeded),
        None => Ok(context.walk),
    }
}

/// The state of one prelude and declaration while a block is read.
#[derive(Default)]
struct Reading {
    /// The declaration being read, so `z-index: 2147483647` is not read as a length. It is the
    /// identifier before a colon, and ends at the next `;`.
    property: Option<String>,
    last_ident: Option<String>,
    /// The previous token was a colon, so a function that follows is a pseudo-class.
    after_colon: bool,
    /// The prelude is an at-rule; it is not a selector.
    at_rule: bool,
}

#[expect(
    clippy::too_many_lines,
    reason = "the walk is one match over every token kind, and the number patterns name every field their variants carry"
)]
fn tokens(css: &str, parser: &mut Parser<'_>, context: &mut Context, depth: usize, frame: Frame) {
    let mut reading = Reading::default();
    loop {
        if context.failure.is_some() {
            return;
        }
        let start = parser.position().byte_index();
        let Ok(token) = parser.next_including_whitespace_and_comments().cloned() else {
            return;
        };
        let end = parser.position().byte_index();
        let editable = start >= context.range_end;
        let colon_before = reading.after_colon;
        if !matches!(token, Token::WhiteSpace(_) | Token::Comment(_)) {
            reading.after_colon = false;
        }
        match &token {
            Token::Number {
                int_value,
                has_sign: _,
                value: _,
            } if editable => {
                let keep =
                    int_value.is_some() && reading.property.as_deref().is_some_and(is_integer_only);
                if !keep {
                    clamp(css, start, end, context);
                }
            }
            Token::Percentage {
                has_sign: _,
                unit_value: _,
                int_value: _,
            }
            | Token::Dimension {
                has_sign: _,
                value: _,
                int_value: _,
                unit: _,
            } if editable => {
                clamp(css, start, end, context);
            }
            Token::Ident(name) => {
                if name.eq_ignore_ascii_case("u")
                    && let Some(range_end) = unicode_range_end(css.as_bytes(), end)
                {
                    context.range_end = range_end;
                }
                reading.last_ident = Some(name.to_ascii_lowercase());
                continue;
            }
            Token::Colon => {
                if let Some(name) = reading.last_ident.take() {
                    reading.property = Some(name);
                }
                reading.after_colon = true;
            }
            Token::Semicolon => {
                reading.property = None;
                reading.at_rule = false;
                context.shape = SelectorShape::default();
            }
            Token::Comma if frame.rules => finish_selector(context, &reading),
            Token::Delim('~') if frame.selector => context.shape.tilde(frame.in_has),
            Token::Delim('+') if frame.selector => context.shape.plus(),
            Token::AtKeyword(name) => {
                reading.at_rule = true;
                if context.imports && name.eq_ignore_ascii_case("import") {
                    import(parser, context, (start, end));
                }
            }
            Token::Function(_)
            | Token::ParenthesisBlock
            | Token::SquareBracketBlock
            | Token::CurlyBracketBlock => {
                if depth >= MAX_BLOCK_DEPTH {
                    context.failure = Some(Exceeded {
                        limit: LimitKind::CssNestingDepth,
                        observed: widen(depth + 1),
                        max: widen(MAX_BLOCK_DEPTH),
                    });
                    return;
                }
                if let Token::Function(name) = &token
                    && colon_before
                    && frame.selector
                {
                    context.shape.function(name);
                }
                let nested_frame = nested_frame(&token, frame, colon_before);
                if matches!(token, Token::CurlyBracketBlock) && frame.rules {
                    finish_selector(context, &reading);
                    reading.at_rule = false;
                }
                let nested = parser.parse_nested_block(|inner| {
                    tokens(css, inner, context, depth + 1, nested_frame);
                    Ok::<(), ParseError<()>>(())
                });
                if matches!(token, Token::CurlyBracketBlock) {
                    context.shape = SelectorShape::default();
                }
                if nested.is_err() {
                    return;
                }
            }
            _ => {}
        }
        if !matches!(token, Token::WhiteSpace(_) | Token::Comment(_)) {
            reading.last_ident = None;
        }
    }
}

/// What the tokens inside `token`'s block are.
fn nested_frame(token: &Token<'_>, frame: Frame, colon_before: bool) -> Frame {
    let inner = |selector, in_has| Frame {
        selector,
        in_has,
        rules: false,
    };
    match token {
        Token::CurlyBracketBlock => Frame {
            selector: true,
            in_has: false,
            rules: true,
        },
        Token::Function(name) if colon_before && frame.selector => {
            if name.eq_ignore_ascii_case("has") {
                inner(true, true)
            } else if name
                .get(..4)
                .is_some_and(|head| head.eq_ignore_ascii_case("nth-"))
            {
                // `2n+1` is an expression, not a combinator.
                inner(false, frame.in_has)
            } else {
                inner(true, frame.in_has)
            }
        }
        _ => inner(false, frame.in_has),
    }
}

/// Adds the cost of the selector just read to the total, unless the prelude is an at-rule.
fn finish_selector(context: &mut Context, reading: &Reading) {
    if !reading.at_rule {
        let total = std::mem::take(&mut context.walk.work);
        context.walk.work = total.plus(&context.shape.work());
    }
    context.shape = SelectorShape::default();
}

/// Properties whose value is an integer that Stylo reads as an `i32`, saturating. A big integer
/// there is not a length, so it is left as written. Everything else is clamped.
fn is_integer_only(property: &str) -> bool {
    matches!(property, "z-index" | "order")
}

/// Records an edit when the number that starts the token at `start..end` is over the limit.
fn clamp(css: &str, start: usize, end: usize, context: &mut Context) {
    let Some(text) = css.get(start..end) else {
        return;
    };
    let bytes = text.as_bytes();
    let sign = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let len = number_len(bytes.get(sign..).unwrap_or_default());
    let Some(number) = text.get(sign..sign + len) else {
        return;
    };
    let unit = text.get(sign + len..).unwrap_or_default();
    let bound = bound_for(unit);
    // An exponent past f64 parses to infinity, which is over the limit too.
    if number.parse::<f64>().is_ok_and(|v| v.abs() > bound.max) {
        context
            .walk
            .numbers
            .push(Edit::fixed(start + sign, start + sign + len, bound.text));
    }
}

fn digits(bytes: &[u8], mut i: usize) -> usize {
    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    i
}

/// The length of the number a numeric token starts with: `12`, `1.5`, `.5`, `1e3`, `1.5e-3`.
/// An exponent only counts when digits follow it, so `1em` is the number 1 and the unit `em`.
pub(super) fn number_len(bytes: &[u8]) -> usize {
    let mut i = digits(bytes, 0);
    if bytes.get(i) == Some(&b'.') {
        let after = digits(bytes, i + 1);
        if after > i + 1 {
            i = after;
        }
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let mut at = i + 1;
        if matches!(bytes.get(at), Some(b'+' | b'-')) {
            at += 1;
        }
        let end = digits(bytes, at);
        if end > at {
            i = end;
        }
    }
    i
}

/// The end of a `unicode-range` whose `u` ends at `after_u`, when `+` and a hex digit or `?`
/// follow it directly.
fn unicode_range_end(bytes: &[u8], after_u: usize) -> Option<usize> {
    if bytes.get(after_u) != Some(&b'+') {
        return None;
    }
    let first = bytes.get(after_u + 1)?;
    if !(first.is_ascii_hexdigit() || *first == b'?') {
        return None;
    }
    let mut i = after_u + 1;
    while bytes
        .get(i)
        .is_some_and(|b| b.is_ascii_hexdigit() || matches!(b, b'?' | b'-'))
    {
        i += 1;
    }
    Some(i)
}

/// Reads the target of an `@import` whose keyword spans `keyword`, then puts the parser back so
/// the caller still walks the tokens of the prelude.
fn import(parser: &mut Parser<'_>, context: &mut Context, keyword: (usize, usize)) {
    let state = parser.state();
    let target = import_target(parser);
    parser.reset(&state);
    context.walk.imports.push(Import { keyword, target });
}

fn import_target(parser: &mut Parser<'_>) -> Option<String> {
    let token = loop {
        let token = parser
            .next_including_whitespace_and_comments()
            .ok()?
            .clone();
        if !matches!(token, Token::WhiteSpace(_) | Token::Comment(_)) {
            break token;
        }
    };
    match token {
        Token::QuotedString(text) | Token::UnquotedUrl(text) => Some(text.as_ref().to_owned()),
        Token::Function(name) if name.eq_ignore_ascii_case("url") => {
            let mut target = None;
            let mut first = true;
            // The block is read to its end: a closure that stops early makes the parser report
            // an error for the input it left.
            let read = parser.parse_nested_block(|inner| {
                while let Ok(token) = inner.next_including_whitespace_and_comments() {
                    if matches!(token, Token::WhiteSpace(_) | Token::Comment(_)) {
                        continue;
                    }
                    if first && let Token::QuotedString(text) = token {
                        target = Some(text.as_ref().to_owned());
                    }
                    first = false;
                }
                Ok::<(), ParseError<()>>(())
            });
            read.ok().and(target)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
