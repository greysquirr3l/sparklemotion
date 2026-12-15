//! Pseudo-classes the engine never matches, rewritten to attribute selectors that the engine
//! does match once Sparklemotion mirrors the state into the attribute.

use cssparser::{Parser, Token};

use super::capabilities::Capability;
use super::walk::{MAX_DEPTH, opens_block, skip_block};

/// A pseudo-class the engine parses but never matches, and the attribute that stands in for it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Mirrored {
    pub(super) pseudo: &'static str,
    /// The attribute selector that replaces it, brackets included.
    pub(super) selector: &'static str,
    pub(super) capability: Capability,
}

const fn mirrored(
    pseudo: &'static str,
    selector: &'static str,
    capability: Capability,
) -> Mirrored {
    Mirrored {
        pseudo,
        selector,
        capability,
    }
}

const MIRRORED: &[Mirrored] = &[
    mirrored(
        "focus-within",
        "[data-sparklemotion-focus-within]",
        Capability::FocusWithin,
    ),
    mirrored(
        "focus-visible",
        "[data-sparklemotion-focus-visible]",
        Capability::FocusVisible,
    ),
    mirrored(
        "placeholder-shown",
        "[data-sparklemotion-placeholder-shown]",
        Capability::PlaceholderShown,
    ),
    mirrored(
        "user-valid",
        "[data-sparklemotion-user-valid]",
        Capability::UserValidity,
    ),
    mirrored(
        "user-invalid",
        "[data-sparklemotion-user-invalid]",
        Capability::UserValidity,
    ),
    mirrored(
        "valid",
        "[data-sparklemotion-valid]",
        Capability::ConstraintValidation,
    ),
    mirrored(
        "invalid",
        "[data-sparklemotion-invalid]",
        Capability::ConstraintValidation,
    ),
    mirrored(
        "required",
        "[data-sparklemotion-required]",
        Capability::ConstraintValidation,
    ),
    mirrored(
        "optional",
        "[data-sparklemotion-optional]",
        Capability::ConstraintValidation,
    ),
    mirrored(
        "popover-open",
        "[data-sparklemotion-popover-open]",
        Capability::PopoverOpen,
    ),
    mirrored("open", "[data-sparklemotion-open]", Capability::Open),
];

/// `::backdrop` of a modal dialog: the `<sparklemotion-backdrop>` element the engine puts right after it.
const BACKDROP: Mirrored = mirrored("backdrop", " + sparklemotion-backdrop", Capability::Open);

/// The attribute that mirrors `pseudo_class` (written with or without its colon), for the
/// engine to set when the state changes.
///
/// ```
/// # #[cfg(feature = "document")]
/// # {
/// use sparklemotion::adapters::secondary::css_shim::mirror_attribute;
///
/// assert_eq!(mirror_attribute(":focus-within"), Some("data-sparklemotion-focus-within"));
/// assert_eq!(mirror_attribute("hover"), None);
/// # }
/// ```
#[must_use]
pub fn mirror_attribute(pseudo_class: &str) -> Option<&'static str> {
    let name = pseudo_class.strip_prefix(':').unwrap_or(pseudo_class);
    MIRRORED
        .iter()
        .find(|m| m.pseudo.eq_ignore_ascii_case(name))
        .and_then(|m| m.selector.strip_prefix('[')?.strip_suffix(']'))
}

/// One pseudo-class to replace: the span of `:name` in the text the walk was given.
#[derive(Debug, Clone, Copy)]
pub(super) struct PseudoEdit {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) mirrored: &'static Mirrored,
}

/// Finds every mirrored pseudo-class in the selector list `text`, at any depth of `:is()`,
/// `:not()`, `:has()`, `:where()` and `:nth-child(... of ...)`. Spans are offset by `offset`.
/// A pseudo-element (`::name`) is never one, except `::backdrop`, which becomes the sibling
/// `sparklemotion-backdrop` element.
pub(super) fn find(text: &str, offset: usize, out: &mut Vec<PseudoEdit>) {
    let mut parser = Parser::new(text);
    walk(&mut parser, offset, 0, out);
}

/// What the token before the current one was.
#[derive(Clone, Copy)]
enum Before {
    Other,
    /// A colon that starts at this offset and ends at the next.
    Colon(usize, usize),
    /// The second colon of `::`, which starts at this offset.
    DoubleColon(usize),
}

fn walk(parser: &mut Parser<'_>, offset: usize, depth: usize, out: &mut Vec<PseudoEdit>) {
    let mut before = Before::Other;
    loop {
        let start = parser.position().byte_index();
        let Ok(token) = parser.next_including_whitespace_and_comments().cloned() else {
            return;
        };
        let end = parser.position().byte_index();
        let next = match &token {
            Token::Colon => match before {
                Before::Colon(colon, colon_end) if colon_end == start => Before::DoubleColon(colon),
                _ => Before::Colon(start, end),
            },
            Token::Ident(name) => {
                if let Before::DoubleColon(at) = before
                    && name.eq_ignore_ascii_case(BACKDROP.pseudo)
                {
                    out.push(PseudoEdit {
                        start: at.saturating_add(offset),
                        end: end.saturating_add(offset),
                        mirrored: &BACKDROP,
                    });
                }
                if let Before::Colon(colon, _) = before
                    && let Some(m) = MIRRORED
                        .iter()
                        .find(|m| m.pseudo.eq_ignore_ascii_case(name))
                {
                    out.push(PseudoEdit {
                        start: colon.saturating_add(offset),
                        end: end.saturating_add(offset),
                        mirrored: m,
                    });
                }
                Before::Other
            }
            Token::Function(_) if depth < MAX_DEPTH => {
                let nested = parser.parse_nested_block(|inner| {
                    walk(inner, offset, depth + 1, out);
                    Ok::<(), cssparser::ParseError<()>>(())
                });
                if nested.is_err() {
                    return;
                }
                Before::Other
            }
            other => {
                // `[attr]`, and a function past the depth cap, are read through so the next
                // offset falls after them.
                if opens_block(other) {
                    skip_block(parser);
                }
                Before::Other
            }
        };
        before = next;
    }
}
