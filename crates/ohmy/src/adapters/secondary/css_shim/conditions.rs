//! `@media` and `@supports` conditions. Only the leaves the shim decides are replaced, each
//! with an always-true or always-false leaf the engine evaluates the same way, so `and`, `or`,
//! `not`, nesting and every other leaf keep their meaning.

use cssparser::{ParseError, Parser, Token};

use super::ShimMedia;
use super::capabilities::Capabilities;
use super::edit::Edit;
use super::properties::{declaration_capability, engine_rejects};
use super::selectors;
use super::walk::{MAX_DEPTH, opens_block, skip_block};
use crate::domain::viewport::{ColorScheme, HoverCapability, MotionPreference};

/// A media feature that is always true for a screen.
pub(super) const MEDIA_TRUE: &str = "(min-width: 0px)";
/// Its negation, which Stylo reads as a valid feature that is false, so an `or` around it
/// still works.
pub(super) const MEDIA_FALSE: &str = "(not (min-width: 0px))";
/// A declaration every engine supports.
pub(super) const SUPPORTS_TRUE: &str = "(display: block)";
/// Its negation.
pub(super) const SUPPORTS_FALSE: &str = "(not (display: block))";

/// The edits one condition needs.
#[derive(Debug, Default)]
pub(super) struct Rewritten {
    pub(super) edits: Vec<Edit>,
    /// A leaf was decided from the media features, so the answer changes when they do.
    pub(super) media_dependent: bool,
}

/// Rewrites the media query list `text`, whose first byte is at `offset` in the stylesheet.
pub(super) fn media(text: &str, offset: usize, features: ShimMedia) -> Rewritten {
    let mut parser = Parser::new(text);
    let mut out = Rewritten::default();
    media_tokens(&mut parser, offset, features, 0, &mut out);
    out
}

/// Rewrites the `@supports` condition `text`, whose first byte is at `offset`.
pub(super) fn supports(text: &str, offset: usize, capabilities: Capabilities) -> Rewritten {
    let mut parser = Parser::new(text);
    let mut out = Rewritten::default();
    supports_tokens(&mut parser, text, offset, capabilities, 0, &mut out);
    out
}

/// The next token that is not whitespace or a comment.
fn significant<'i>(parser: &mut Parser<'i>) -> Option<Token<'i>> {
    loop {
        match parser.next_including_whitespace_and_comments() {
            Ok(Token::WhiteSpace(_) | Token::Comment(_)) => {}
            Ok(token) => return Some(token.clone()),
            Err(_) => return None,
        }
    }
}

/// Reads to the end of the current block so the parser does not report what was left.
fn drain(parser: &mut Parser<'_>) {
    while parser.next_including_whitespace_and_comments().is_ok() {}
}

fn media_tokens(
    parser: &mut Parser<'_>,
    offset: usize,
    features: ShimMedia,
    depth: usize,
    out: &mut Rewritten,
) {
    loop {
        let start = parser.position().byte_index();
        let Ok(token) = parser.next_including_whitespace_and_comments().cloned() else {
            return;
        };
        if !matches!(token, Token::ParenthesisBlock) || depth >= MAX_DEPTH {
            if opens_block(&token) {
                skip_block(parser);
            }
            continue;
        }
        let verdict = parser.parse_nested_block(|inner| {
            Ok::<_, ParseError<()>>(media_in_parens(inner, offset, features, depth + 1, out))
        });
        let end = parser.position().byte_index();
        if let Ok(Some(answer)) = verdict {
            let atom = if answer { MEDIA_TRUE } else { MEDIA_FALSE };
            out.edits
                .push(Edit::fixed(start + offset, end + offset, atom));
            out.media_dependent = true;
        }
    }
}

/// The inside of one `( ... )`: a feature the shim decides gives its answer; anything else is
/// walked for nested parentheses.
fn media_in_parens(
    parser: &mut Parser<'_>,
    offset: usize,
    features: ShimMedia,
    depth: usize,
    out: &mut Rewritten,
) -> Option<bool> {
    let state = parser.state();
    if let Some(verdict) = media_feature(parser, features) {
        drain(parser);
        return Some(verdict);
    }
    parser.reset(&state);
    media_tokens(parser, offset, features, depth, out);
    None
}

/// `name` or `name: value`, answered when the shim decides `name` and knows `value`.
fn media_feature(parser: &mut Parser<'_>, features: ShimMedia) -> Option<bool> {
    let Some(Token::Ident(name)) = significant(parser) else {
        return None;
    };
    let value = match significant(parser) {
        None => None,
        Some(Token::Colon) => {
            let Some(Token::Ident(value)) = significant(parser) else {
                return None;
            };
            if significant(parser).is_some() {
                return None;
            }
            Some(value.to_ascii_lowercase())
        }
        Some(_) => return None,
    };
    evaluate(&name.to_ascii_lowercase(), value.as_deref(), features)
}

/// The answer for one media feature, or `None` for a feature or value the shim leaves alone.
/// An unknown value is left for the engine, which makes the whole query false, as a browser
/// does.
fn evaluate(name: &str, value: Option<&str>, features: ShimMedia) -> Option<bool> {
    match name {
        "prefers-reduced-motion" => {
            let reduce = features.motion == MotionPreference::Reduce;
            match value {
                None | Some("reduce") => Some(reduce),
                Some("no-preference") => Some(!reduce),
                Some(_) => None,
            }
        }
        "prefers-color-scheme" => match value {
            None => Some(true),
            Some("light") => Some(features.color_scheme == ColorScheme::Light),
            Some("dark") => Some(features.color_scheme == ColorScheme::Dark),
            Some(_) => None,
        },
        "hover" | "any-hover" => {
            let hover = features.hover == HoverCapability::Hover;
            match value {
                None | Some("hover") => Some(hover),
                Some("none") => Some(!hover),
                Some(_) => None,
            }
        }
        _ => None,
    }
}

fn supports_tokens(
    parser: &mut Parser<'_>,
    text: &str,
    offset: usize,
    capabilities: Capabilities,
    depth: usize,
    out: &mut Rewritten,
) {
    loop {
        let start = parser.position().byte_index();
        let Ok(token) = parser.next_including_whitespace_and_comments().cloned() else {
            return;
        };
        match token {
            Token::ParenthesisBlock if depth < MAX_DEPTH => {
                let verdict = parser.parse_nested_block(|inner| {
                    Ok::<_, ParseError<()>>(supports_in_parens(
                        inner,
                        text,
                        offset,
                        capabilities,
                        depth + 1,
                        out,
                    ))
                });
                let end = parser.position().byte_index();
                if let Ok(Some(answer)) = verdict {
                    let atom = if answer {
                        SUPPORTS_TRUE
                    } else {
                        SUPPORTS_FALSE
                    };
                    out.edits
                        .push(Edit::fixed(start + offset, end + offset, atom));
                }
            }
            Token::Function(name) if name.eq_ignore_ascii_case("selector") => {
                let content_start = parser.position().byte_index();
                let read = parser.parse_nested_block(|inner| {
                    drain(inner);
                    Ok::<(), ParseError<()>>(())
                });
                let end = parser.position().byte_index();
                let content_end = if text.as_bytes().get(end.saturating_sub(1)) == Some(&b')') {
                    end - 1
                } else {
                    end
                };
                if read.is_ok()
                    && let Some(selector) = text.get(content_start..content_end)
                {
                    selector_leaf(
                        selector,
                        content_start + offset,
                        (start + offset, end + offset),
                        capabilities,
                        out,
                    );
                }
            }
            other => {
                if opens_block(&other) {
                    skip_block(parser);
                }
            }
        }
    }
}

/// The inside of one `( ... )`: a declaration the shim decides gives its answer; anything else
/// is walked for nested conditions.
fn supports_in_parens(
    parser: &mut Parser<'_>,
    text: &str,
    offset: usize,
    capabilities: Capabilities,
    depth: usize,
    out: &mut Rewritten,
) -> Option<bool> {
    let state = parser.state();
    if let Some(Token::Ident(name)) = significant(parser)
        && significant(parser) == Some(Token::Colon)
    {
        let value_start = parser.position();
        drain(parser);
        let value = parser.slice_from(value_start).trim();
        let name = name.to_ascii_lowercase();
        let capability = declaration_capability(&name, value)?;
        return if !capabilities.supports(capability) {
            Some(false)
        } else if engine_rejects(&name, value) {
            Some(true)
        } else {
            None
        };
    }
    parser.reset(&state);
    supports_tokens(parser, text, offset, capabilities, depth, out);
    None
}

/// `selector(...)`: when every mirrored pseudo-class in it is implemented, they are rewritten in
/// place and the engine answers for the rest of the selector; otherwise the leaf is false.
fn selector_leaf(
    selector: &str,
    selector_offset: usize,
    leaf: (usize, usize),
    capabilities: Capabilities,
    out: &mut Rewritten,
) {
    let mut found = Vec::new();
    selectors::find(selector, selector_offset, &mut found);
    if found.is_empty() {
        return;
    }
    if found
        .iter()
        .all(|f| capabilities.supports(f.mirrored.capability))
    {
        out.edits.extend(
            found
                .iter()
                .map(|f| Edit::fixed(f.start, f.end, f.mirrored.selector)),
        );
    } else {
        out.edits.push(Edit::fixed(leaf.0, leaf.1, SUPPORTS_FALSE));
    }
}
