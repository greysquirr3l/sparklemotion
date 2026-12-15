//! Clamping the HTML attributes that carry a length.
//!
//! Blitz maps a handful of legacy attributes to CSS (`width`, `height`, `hspace`, `vspace`,
//! `border`, the `body` margins) and reads `rows`, `cols` and a replaced element's `width` and
//! `height` as numbers. A value past what float layout can carry makes Parley assert while it
//! breaks a line, exactly as a huge CSS length does (`<table width=40000000>` is enough). This
//! module finds those values and clamps them to the same bound the CSS clamp uses
//! (the pixel bound in [`css_tokens`](super::css_tokens)), keeping the sign, the unit and every other byte as written.
//!
//! Which attributes count is taken from Blitz's own code, not from the HTML spec: an attribute
//! Blitz does not read cannot panic it, and an edit to one would only alter a document for no
//! reason. `cellpadding`, `cellspacing`, `<font size>` and `<input size>` are not read, so they
//! are left alone. Each attribute is read with the grammar Blitz applies to it:
//!
//! - `width` and `height` on table parts, `hr`, `img`, `object`, `embed`, `iframe`, `video`,
//!   `marquee` and `input`, and `hspace` and `vspace` on the elements that take them, go through
//!   Stylo's "rules for parsing dimension values": whitespace, then digits with one optional
//!   `.`, then an optional `%`. Only the digits are replaced. `1e30` reads as `1` there, and is
//!   left alone.
//! - `border` on `img`, `object` and `input`, and `marginwidth`, `marginheight`, `leftmargin`
//!   and `topmargin` on `body`, are unsigned integers.
//! - `width` and `height` on `svg` take a CSS number and a unit, so an exponent counts.
//! - `rows` and `cols` on `textarea`, and `width` and `height` on the replaced elements, are
//!   parsed whole as an `f32`, which also accepts `1e30` and `inf`. A value that is not finite
//!   or is past the bound is replaced whole.

use std::borrow::Cow;

use super::css_tokens::{Bound, PIXELS, RELATIVE, bound_for, number_len};
use super::edit::Edit;

const CLAMPED: &str = PIXELS.text;
const CLAMPED_NEGATIVE: &str = "-2097152";
const ZERO: &str = "0";

const fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0c | b'\r')
}

fn any(name: &[u8], list: &[&str]) -> bool {
    list.iter()
        .any(|item| name.eq_ignore_ascii_case(item.as_bytes()))
}

/// The edits that clamp the length in `value`, the text of attribute `name` on element `tag`.
/// The ranges are in `value`.
pub(super) fn clamp_attribute(tag: &[u8], name: &[u8], value: &str) -> Vec<Edit> {
    let sized = any(
        tag,
        &[
            "table", "col", "colgroup", "thead", "tbody", "tfoot", "tr", "td", "th", "hr",
            "iframe", "embed", "video", "object", "img", "marquee", "input",
        ],
    );
    let spaced = any(tag, &["embed", "img", "object", "marquee", "input"]);
    let replaced = any(tag, &["img", "canvas", "video", "embed", "iframe", "svg"]);
    let is_size = any(name, &["width", "height"]);
    if replaced
        && is_size
        && let Some(edit) = whole_float(value)
    {
        return vec![edit];
    }
    if any(tag, &["textarea"]) && any(name, &["rows", "cols"]) {
        return whole_float(value).into_iter().collect();
    }
    let edit = if any(tag, &["svg"]) && is_size {
        svg_number(value)
    } else if (sized && is_size) || (spaced && any(name, &["hspace", "vspace"])) {
        dimension(value)
    } else if (any(tag, &["img", "object", "input"]) && name.eq_ignore_ascii_case(b"border"))
        || (any(tag, &["body"])
            && any(
                name,
                &["marginwidth", "marginheight", "leftmargin", "topmargin"],
            ))
    {
        integer(value)
    } else {
        None
    };
    edit.into_iter().collect()
}

/// `value` with its length clamped, for a value set through the mutation API, where the text
/// is already decoded.
pub(super) fn clamp_attribute_text<'a>(tag: &[u8], name: &[u8], value: &'a str) -> Cow<'a, str> {
    let edits = clamp_attribute(tag, name, value);
    if edits.is_empty() {
        Cow::Borrowed(value)
    } else {
        Cow::Owned(super::edit::apply(value, &edits))
    }
}

/// The edit for a run of digits at `start..end` of `value`, when it is over the bound.
fn clamp_digits(value: &str, start: usize, end: usize, bound: Bound) -> Option<Edit> {
    let over = value
        .get(start..end)?
        .parse::<f64>()
        .is_ok_and(|v| v > bound.max);
    over.then(|| Edit::fixed(start, end, bound.text))
}

/// Stylo's `parse_length`: whitespace, a digit, then digits and at most one `.`.
fn dimension(value: &str) -> Option<Edit> {
    let bytes = value.as_bytes();
    let start = bytes.iter().take_while(|b| is_space(**b)).count();
    if !bytes.get(start).is_some_and(u8::is_ascii_digit) {
        return None;
    }
    let mut end = start;
    let mut dot = false;
    while let Some(b) = bytes.get(end) {
        match b {
            b'0'..=b'9' => end += 1,
            b'.' if !dot => {
                dot = true;
                end += 1;
            }
            _ => break,
        }
    }
    let bound = if bytes.get(end) == Some(&b'%') {
        RELATIVE
    } else {
        PIXELS
    };
    clamp_digits(value, start, end, bound)
}

/// An unsigned integer: whitespace, an optional sign, digits. The sign stays.
fn integer(value: &str) -> Option<Edit> {
    let bytes = value.as_bytes();
    let mut start = bytes.iter().take_while(|b| is_space(**b)).count();
    if matches!(bytes.get(start), Some(b'+' | b'-')) {
        start += 1;
    }
    let digits = bytes
        .get(start..)?
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if digits == 0 {
        return None;
    }
    clamp_digits(value, start, start + digits, PIXELS)
}

/// The `svg` size attribute: a CSS number, so an exponent counts, then a unit or `%`.
fn svg_number(value: &str) -> Option<Edit> {
    let bytes = value.as_bytes();
    let start = bytes.iter().take_while(|b| b.is_ascii_whitespace()).count();
    let len = number_len(bytes.get(start..)?);
    let unit = value.get(start + len..).unwrap_or_default().trim();
    clamp_digits(value, start, start + len, bound_for(unit))
}

/// A value Rust's `f32` parser reads as a number that is not finite or is past the bound.
fn whole_float(value: &str) -> Option<Edit> {
    let number = value.parse::<f32>().ok()?;
    let with = if number.is_nan() {
        ZERO
    } else if number.is_finite() && f64::from(number.abs()) <= PIXELS.max {
        return None;
    } else if number.is_sign_negative() {
        CLAMPED_NEGATIVE
    } else {
        CLAMPED
    };
    Some(Edit::fixed(0, value.len(), with))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clamp(tag: &str, name: &str, value: &str) -> String {
        clamp_attribute_text(tag.as_bytes(), name.as_bytes(), value).into_owned()
    }

    #[test]
    fn a_table_width_past_the_bound_is_clamped_and_keeps_its_unit() {
        assert_eq!(clamp("table", "width", "40000000"), "2097152");
        assert_eq!(clamp("td", "width", "99999999999"), "2097152");
        assert_eq!(clamp("td", "WIDTH", " 99999999999px"), " 2097152px");
        assert_eq!(clamp("TABLE", "height", "99999999.5%"), "52428%");
        assert_eq!(clamp("img", "hspace", "40000000"), "2097152");
        assert_eq!(clamp("img", "border", "4000000000"), "2097152");
        assert_eq!(clamp("body", "marginwidth", "+99999999"), "+2097152");
    }

    #[test]
    fn lengths_in_bound_and_unmapped_attributes_are_left_alone() {
        for (tag, name, value) in [
            ("table", "width", "800"),
            ("table", "width", "100%"),
            ("td", "width", "2097152"),
            ("td", "width", "1e30"),
            ("td", "width", "-99999999"),
            ("table", "cellpadding", "99999999999"),
            ("table", "cellspacing", "99999999999"),
            ("table", "border", "99999999999"),
            ("font", "size", "99999999999"),
            ("input", "size", "99999999999"),
            ("div", "width", "99999999999"),
            ("a", "height", "99999999999"),
            ("img", "alt", "99999999999"),
            ("td", "colspan", "99999999999"),
        ] {
            assert_eq!(clamp(tag, name, value), value, "{tag} {name}={value}");
        }
    }

    #[test]
    fn a_replaced_element_size_is_read_whole_as_a_float() {
        assert_eq!(clamp("canvas", "width", "1e30"), "2097152");
        assert_eq!(clamp("canvas", "height", "-1e30"), "-2097152");
        assert_eq!(clamp("canvas", "width", "inf"), "2097152");
        assert_eq!(clamp("canvas", "width", "nan"), "0");
        assert_eq!(clamp("img", "width", "1e30"), "2097152");
        assert_eq!(clamp("canvas", "width", "300"), "300");
        assert_eq!(clamp("textarea", "rows", "1e38"), "2097152");
        assert_eq!(clamp("textarea", "cols", "99999999"), "2097152");
        assert_eq!(clamp("textarea", "cols", "20"), "20");
    }

    #[test]
    fn an_svg_size_counts_an_exponent() {
        assert_eq!(clamp("svg", "width", "1e30px"), "2097152px");
        assert_eq!(clamp("svg", "height", "99999999em"), "52428em");
        assert_eq!(clamp("svg", "width", "10em"), "10em");
    }
}
