//! The quirks-mode rules that change how a value is read.
//!
//! In quirks mode a browser reads two kinds of value differently (the quirks standard, §3.1
//! and §3.2):
//!
//! - a colour written without its hash (`color: f00`) is a colour (CSS Color 4, Appendix B);
//! - a length written without its unit (`width: 10`) is a length in pixels (CSS Values 4,
//!   Appendix C).
//!
//! The rules live in the browser's CSS parser, which Sparklemotion does not have. The shim
//! reads the value with the same tokenizer the parser uses and writes the value the parser
//! would have read, so the engine sees what Chrome sees.
//!
//! The properties are the ones Chrome accepts a unitless length for, measured against it
//! (CSS Values 4, Appendix C).

use cssparser::{Parser, Token};

use super::edit::Edit;

/// The properties whose value a number without a unit is a length in quirks mode.
const LENGTH_PROPERTIES: &[&str] = &[
    "border-bottom-width",
    "border-left-width",
    "border-right-width",
    "border-spacing",
    "border-top-width",
    "border-width",
    "bottom",
    "font-size",
    "height",
    "left",
    "letter-spacing",
    "margin",
    "margin-bottom",
    "margin-left",
    "margin-right",
    "margin-top",
    "max-height",
    "max-width",
    "min-height",
    "min-width",
    "padding",
    "padding-bottom",
    "padding-left",
    "padding-right",
    "padding-top",
    "right",
    "text-indent",
    "top",
    "width",
    "word-spacing",
];

/// The properties whose value a colour without its hash is a colour in quirks mode.
///
/// Chrome reads such a colour for the `color`, `background-color` and `border-*-color`
/// properties alone, and only in the three and six digit forms.
const COLOUR_PROPERTIES: &[&str] = &[
    "background-color",
    "border-bottom-color",
    "border-color",
    "border-left-color",
    "border-right-color",
    "border-top-color",
    "color",
];

/// The edits the quirks-mode rules make to the value of `property`, which starts at `at` in
/// the text of the stylesheet.
pub(super) fn value_edits(property: &str, value: &str, at: usize) -> Vec<Edit> {
    if value.contains('(') {
        // A value with a function in it is read by the grammar of that function, which the
        // rules do not touch: `calc(10 + 5)` is not a length in either mode.
        return Vec::new();
    }
    if LENGTH_PROPERTIES.contains(&property) {
        return lengths(value, at);
    }
    if COLOUR_PROPERTIES.contains(&property) {
        return colours(value, at);
    }
    Vec::new()
}

/// The edits that give every number without a unit the unit `px`.
fn lengths(value: &str, at: usize) -> Vec<Edit> {
    let mut edits = Vec::new();
    let mut parser = Parser::new(value);
    loop {
        let Ok(token) = parser.next_including_whitespace_and_comments().cloned() else {
            break;
        };
        let end = parser.position().byte_index();
        if let Token::Number { .. } = &token {
            // A number without a unit: a dimension or a percentage has one, so it is left
            // alone.
            edits.push(Edit::fixed(at + end, at + end, "px"));
        }
    }
    edits
}

/// The edits that give a colour written without its hash the hash it needs.
///
/// Chrome reads such a colour in two ways, and the shim writes the value the browser's
/// parser would have read. A name of three or six hex digits is a colour the way `#f00` is
/// one, so the hash is all it lacks. A value that starts with a digit is a number or a
/// dimension rather than a name, and Chrome reads its digits as the number of the colour:
/// `00f` is `#00000f`.
fn colours(value: &str, at: usize) -> Vec<Edit> {
    // The `!important` marker is not part of the value.
    let trimmed = value.trim();
    let offset = value.find(trimmed).unwrap_or(0);
    let text = match trimmed.find('!') {
        Some(bang) => trimmed[..bang].trim_end(),
        None => trimmed,
    };
    if text.is_empty() || text.contains(char::is_whitespace) {
        // No value, or more than one value: not a colour.
        return Vec::new();
    }
    let start = at + offset;
    if text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
        // A name of three or six hex digits is a colour the way `#f00` is one.
        if matches!(text.len(), 3 | 6) && text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return vec![Edit::fixed(start, start, "#")];
        }
        return Vec::new();
    }
    // A number or a dimension of one to six hex digits is the number of the colour.
    if matches!(text.len(), 1..=6) && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return vec![Edit::owned(start, start + text.len(), format!("#{text:0>6}"))];
    }
    Vec::new()
}
