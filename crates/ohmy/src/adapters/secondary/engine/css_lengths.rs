//! Clamping CSS numbers that are too large for float layout.
//!
//! A length whose value overflows `f32` makes Parley assert while it breaks a line, because
//! the advance it computes no longer fits the space it was given (`padding:1e38px` is enough).
//! Browsers do not overflow: they clamp a length to the largest magnitude their layout engine
//! can carry. This module does the same, so the value that reaches Blitz is one the engine can
//! lay out.
//!
//! The scan is a single linear pass. It reads the numbers a declaration may hold and leaves
//! everything else alone: comments, strings and `url(...)` bodies are skipped, because a
//! number inside them is not a length. It cannot tell a length from a `z-index` or an
//! `opacity`, so those are clamped too, which no real stylesheet notices.

use super::edit::Edit;

/// The largest magnitude a CSS number may have. Blink and Firefox cap layout magnitudes
/// around 2^25, which is far below the `f32` ceiling where the arithmetic in Parley starts
/// to overflow.
const MAX_NUMBER: f64 = 33_554_428.0;

/// The text an over-large number is replaced with.
const CLAMPED: &str = "33554428";

fn at(bytes: &[u8], i: usize) -> Option<u8> {
    bytes.get(i).copied()
}

/// The numbers in a stylesheet that are too large, as edits that replace them. The edits are
/// sorted by position and do not overlap.
pub(super) fn clamp_css_lengths(css: &str) -> Vec<Edit> {
    let bytes = css.as_bytes();
    let mut edits = Vec::new();
    let mut i = 0_usize;
    while let Some(c) = at(bytes, i) {
        i = match c {
            b'/' if at(bytes, i + 1) == Some(b'*') => skip_comment(bytes, i),
            b'"' | b'\'' => skip_string(bytes, i, c),
            b'u' | b'U' if starts_url(bytes, i) => skip_url(bytes, i),
            c if c.is_ascii_digit()
                || (c == b'.' && at(bytes, i + 1).is_some_and(|d| d.is_ascii_digit())) =>
            {
                let end = number_end(bytes, i);
                push_clamp(bytes, i, end, &mut edits);
                end.max(i + 1)
            }
            // A sign only starts a number when a digit follows it.
            b'+' | b'-' if starts_number(bytes, i) => {
                let end = number_end(bytes, i + 1);
                push_clamp(bytes, i, end, &mut edits);
                end.max(i + 1)
            }
            _ => i + 1,
        };
    }
    edits
}

/// The text of a stylesheet with every over-large number clamped.
pub(super) fn clamp_css_text(css: &str) -> String {
    let edits = clamp_css_lengths(css);
    if edits.is_empty() {
        return css.to_owned();
    }
    super::edit::apply(css, &edits)
}

/// Records an edit when the number between `start` and `end` is over the limit.
fn push_clamp(bytes: &[u8], start: usize, end: usize, edits: &mut Vec<Edit>) {
    let Some(text) = bytes
        .get(start..end)
        .and_then(|s| std::str::from_utf8(s).ok())
    else {
        return;
    };
    let Ok(value) = text.parse::<f64>() else {
        return;
    };
    // An exponent past f64 parses to infinity, which is over the limit too.
    if value.abs() <= MAX_NUMBER {
        return;
    }
    edits.push(Edit {
        start,
        end,
        with: CLAMPED,
    });
}

fn digits_end(bytes: &[u8], mut i: usize) -> usize {
    while at(bytes, i).is_some_and(|c| c.is_ascii_digit()) {
        i += 1;
    }
    i
}

/// The end of a number that starts at `start`: `12`, `1.5`, `.5`, `1e3`, `1.5e-3`.
fn number_end(bytes: &[u8], start: usize) -> usize {
    let mut i = digits_end(bytes, start);
    let mut seen_digit = i > start;
    if at(bytes, i) == Some(b'.') {
        let after_dot = digits_end(bytes, i + 1);
        if after_dot > i + 1 {
            seen_digit = true;
            i = after_dot;
        }
    }
    if !seen_digit {
        return start;
    }
    // An exponent only counts when digits follow it; `1e` is the number 1 and the start of an
    // identifier, and `1em` is the number 1 with the unit `em`.
    if matches!(at(bytes, i), Some(b'e' | b'E')) {
        let mut after = i + 1;
        if matches!(at(bytes, after), Some(b'+' | b'-')) {
            after += 1;
        }
        let end = digits_end(bytes, after);
        if end > after {
            i = end;
        }
    }
    i
}

/// Whether a signed number starts at `i`.
fn starts_number(bytes: &[u8], i: usize) -> bool {
    match at(bytes, i + 1) {
        Some(c) if c.is_ascii_digit() => true,
        Some(b'.') => at(bytes, i + 2).is_some_and(|c| c.is_ascii_digit()),
        _ => false,
    }
}

/// Whether `i` starts the function `url(`.
fn starts_url(bytes: &[u8], i: usize) -> bool {
    bytes
        .get(i..i + 4)
        .is_some_and(|w| w.eq_ignore_ascii_case(b"url("))
}

/// The end of a comment that starts at `i`.
fn skip_comment(bytes: &[u8], i: usize) -> usize {
    let mut cursor = i + 2;
    while cursor < bytes.len() {
        if at(bytes, cursor) == Some(b'*') && at(bytes, cursor + 1) == Some(b'/') {
            return cursor + 2;
        }
        cursor += 1;
    }
    bytes.len()
}

/// The end of a string that starts at `i` with the given quote. A backslash escapes the next
/// byte, an unescaped newline ends the string, and an unterminated one runs to the end.
fn skip_string(bytes: &[u8], i: usize, quote: u8) -> usize {
    let mut cursor = i + 1;
    while let Some(c) = at(bytes, cursor) {
        match c {
            b'\\' => cursor += 2,
            b'\n' => return cursor,
            c if c == quote => return cursor + 1,
            _ => cursor += 1,
        }
    }
    bytes.len()
}

/// The end of a `url(...)` body that starts at `i`.
fn skip_url(bytes: &[u8], i: usize) -> usize {
    let mut cursor = i + 4;
    while at(bytes, cursor).is_some_and(|c| c.is_ascii_whitespace()) {
        cursor += 1;
    }
    if let Some(quote @ (b'"' | b'\'')) = at(bytes, cursor) {
        return skip_string(bytes, cursor, quote);
    }
    while at(bytes, cursor).is_some_and(|c| c != b')') {
        cursor += 1;
    }
    (cursor + 1).min(bytes.len())
}
