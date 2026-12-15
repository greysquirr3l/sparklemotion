//! Reads the contents of an extracted rule (`@starting-style`, `@container`) into the report:
//! its style rules with their selectors, and their declarations.

use std::cell::Cell;

use cssparser::{ParseError, Parser, Token};

use super::report::{ExtractedDeclaration, ExtractedStyle, SourceLocation};
use super::selectors;
use super::walk::{opens_block, skip_block};

/// What one collection reads with.
pub(super) struct Collect<'a> {
    /// The whole stylesheet: positions from the parser index into it.
    pub(super) css: &'a str,
    /// How deep blocks may nest before the rest is skipped.
    pub(super) max_depth: usize,
    /// Set when part of the contents could not be read (too deep, or a block the parser gave
    /// up on), so the report for this rule is not the whole rule.
    pub(super) incomplete: Cell<bool>,
}

/// Reads the statements of one block. `path` holds the selectors of the style rules around it,
/// outermost first; declarations found directly in the block belong to that path.
pub(super) fn collect(
    parser: &mut Parser<'_>,
    with: &Collect<'_>,
    path: &mut Vec<String>,
    depth: usize,
    styles: &mut Vec<ExtractedStyle>,
) {
    let slot = styles.len();
    let mut declarations = Vec::new();
    let mut first: Option<usize> = None;
    loop {
        let start = parser.position().byte_index();
        let Ok(token) = parser.next_including_whitespace_and_comments().cloned() else {
            break;
        };
        match token {
            Token::WhiteSpace(_) | Token::Comment(_) | Token::Semicolon => {}
            Token::AtKeyword(_) => {
                // A group rule inside (`@media`): its rules belong to the same path.
                if skip_to_block(parser) {
                    descend(parser, with, path, depth, styles);
                }
            }
            Token::Ident(name) => {
                let name_end = parser.position().byte_index();
                match statement(parser) {
                    Ended::Declaration { colon_end, end } => {
                        if let Some(d) = declaration(with.css, &name, name_end, colon_end, end) {
                            first.get_or_insert(start);
                            declarations.push(d);
                        }
                    }
                    Ended::Rule { prelude_end } => {
                        rule(parser, with, path, depth, styles, (start, prelude_end));
                    }
                }
            }
            other => {
                if opens_block(&other) {
                    skip_block(parser);
                }
                if let Ended::Rule { prelude_end } = statement(parser) {
                    rule(parser, with, path, depth, styles, (start, prelude_end));
                }
            }
        }
    }
    if let Some(start) = first {
        styles.insert(
            slot.min(styles.len()),
            ExtractedStyle {
                selectors: path.clone(),
                declarations,
                location: SourceLocation::of(with.css, start),
            },
        );
    }
}

/// How a statement ended.
enum Ended {
    /// At `;` or the end of the block. `colon_end` is after the first colon, if any.
    Declaration {
        colon_end: Option<usize>,
        end: usize,
    },
    /// At a `{}` block, which is the next thing the parser reads.
    Rule { prelude_end: usize },
}

/// Reads the rest of a statement whose first token was just read.
fn statement(parser: &mut Parser<'_>) -> Ended {
    let mut colon_end = None;
    loop {
        let at = parser.position().byte_index();
        match parser.next_including_whitespace_and_comments() {
            Err(_) | Ok(Token::Semicolon) => {
                return Ended::Declaration { colon_end, end: at };
            }
            Ok(Token::CurlyBracketBlock) => return Ended::Rule { prelude_end: at },
            Ok(Token::Colon) if colon_end.is_none() => {
                colon_end = Some(parser.position().byte_index());
            }
            Ok(token) => {
                if opens_block(token) {
                    skip_block(parser);
                }
            }
        }
    }
}

/// Moves past an at-rule prelude. True when it ends in a `{}` block.
fn skip_to_block(parser: &mut Parser<'_>) -> bool {
    loop {
        match parser.next_including_whitespace_and_comments() {
            Err(_) | Ok(Token::Semicolon) => return false,
            Ok(Token::CurlyBracketBlock) => return true,
            Ok(_) => {}
        }
    }
}

fn rule(
    parser: &mut Parser<'_>,
    with: &Collect<'_>,
    path: &mut Vec<String>,
    depth: usize,
    styles: &mut Vec<ExtractedStyle>,
    prelude: (usize, usize),
) {
    let text = with.css.get(prelude.0..prelude.1).unwrap_or_default();
    path.push(rewritten_selector(text));
    descend(parser, with, path, depth, styles);
    path.pop();
}

fn descend(
    parser: &mut Parser<'_>,
    with: &Collect<'_>,
    path: &mut Vec<String>,
    depth: usize,
    styles: &mut Vec<ExtractedStyle>,
) {
    if depth + 1 >= with.max_depth {
        with.incomplete.set(true);
        skip_block(parser);
        return;
    }
    let read = parser.parse_nested_block(|inner| {
        collect(inner, with, path, depth + 1, styles);
        Ok::<(), ParseError<()>>(())
    });
    if read.is_err() {
        with.incomplete.set(true);
    }
}

/// A selector as written, with the mirrored pseudo-classes in their attribute form, trimmed.
pub(super) fn rewritten_selector(text: &str) -> String {
    let mut found = Vec::new();
    selectors::find(text, 0, &mut found);
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for f in &found {
        if let Some(before) = text.get(cursor..f.start) {
            out.push_str(before);
            out.push_str(f.mirrored.selector);
            cursor = f.end;
        }
    }
    out.push_str(text.get(cursor..).unwrap_or_default());
    out.trim().to_owned()
}

/// `name: value [!important]` between the name and `end`.
fn declaration(
    css: &str,
    name: &str,
    name_end: usize,
    colon_end: Option<usize>,
    end: usize,
) -> Option<ExtractedDeclaration> {
    let colon_end = colon_end?;
    // Only whitespace may sit between the name and its colon.
    if !css
        .get(name_end..colon_end.saturating_sub(1))?
        .trim()
        .is_empty()
    {
        return None;
    }
    let raw = css.get(colon_end..end)?.trim();
    let (value, important) = split_important(raw);
    let name = if name.starts_with("--") {
        name.to_owned()
    } else {
        name.to_ascii_lowercase()
    };
    Some(ExtractedDeclaration {
        name,
        value: value.to_owned(),
        important,
    })
}

/// Splits a trailing `!important` (any case, spaces allowed after `!`) off a value.
pub(super) fn split_important(value: &str) -> (&str, bool) {
    if let Some(bang) = value.rfind('!') {
        let tail = value.get(bang + 1..).unwrap_or_default().trim();
        if tail.eq_ignore_ascii_case("important") {
            return (value.get(..bang).unwrap_or_default().trim_end(), true);
        }
    }
    (value, false)
}
