//! Reading and writing attribute values as the HTML parser does.
//!
//! The pre-parse scan sees an attribute value as it is written in the source. Blitz sees what the
//! parser makes of it, with character references decoded, so `width="&#52;0000000"` is a width
//! of 40 000 000. A scan that reads the source text misses it. This module decodes the
//! references that can hide digits, whitespace, a sign or markup, and encodes a replacement
//! value back so it survives the parser unchanged.

/// The code point a numeric reference stands for, with the parser's replacement for one that is
/// not a character.
fn code_point(code: u32) -> char {
    char::from_u32(code)
        .filter(|c| *c != '\0')
        .unwrap_or('\u{fffd}')
}

/// Reads a numeric character reference after `&#`. The reference ends at the first byte that is
/// not a digit, and a `;` after it is part of it, as in HTML (a missing `;` is a parse error
/// the parser recovers from). Returns the character and how many bytes of `tail` it used.
fn numeric(tail: &str) -> Option<(char, usize)> {
    let hex = tail.starts_with(['x', 'X']);
    let digits_at = usize::from(hex);
    let radix = if hex { 16 } else { 10 };
    let digits = tail
        .get(digits_at..)?
        .bytes()
        .take_while(|b| char::from(*b).is_digit(radix))
        .count();
    if digits == 0 {
        return None;
    }
    let text = tail.get(digits_at..digits_at + digits)?;
    // A value too long for u32 is far past the last code point, so it decodes to U+FFFD.
    let code = u32::from_str_radix(text, radix).unwrap_or(u32::MAX);
    let used =
        digits_at + digits + usize::from(tail.as_bytes().get(digits_at + digits) == Some(&b';'));
    Some((code_point(code), used))
}

/// Reads a named reference after `&`: the character and how many bytes of `tail` it used.
fn named(tail: &str) -> Option<(char, usize)> {
    let end = tail.find(';').filter(|end| *end <= 8)?;
    let ch = match tail.get(..end)? {
        "lt" => '<',
        "gt" => '>',
        "amp" => '&',
        "quot" => '"',
        "apos" => '\'',
        "Tab" => '\t',
        "NewLine" => '\n',
        _ => return None,
    };
    Some((ch, end + 1))
}

/// Decodes the character references that can hide markup, digits or whitespace in an attribute
/// value: the five that name `< > & " '`, `&Tab;`, `&NewLine;`, and every numeric reference.
/// Any other named reference is left as written, which only under-reads.
pub(super) fn decode_entities(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(amp) = rest.find('&') {
        out.push_str(rest.get(..amp).unwrap_or_default());
        let tail = rest.get(amp + 1..).unwrap_or_default();
        let decoded = tail.strip_prefix('#').map_or_else(
            || named(tail),
            |number| numeric(number).map(|(ch, used)| (ch, used + 1)),
        );
        if let Some((ch, used)) = decoded {
            out.push(ch);
            rest = tail.get(used..).unwrap_or_default();
        } else {
            out.push('&');
            rest = tail;
        }
    }
    out.push_str(rest);
    out
}

/// Encodes `text` so that, put in place of an attribute value written with any quoting, the
/// parser reads it back as `text`.
pub(super) fn encode_attribute(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if c.is_whitespace() || c.is_control() => {
                out.push_str("&#");
                out.push_str(&u32::from(c).to_string());
                out.push(';');
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_the_references_that_hide_digits_and_whitespace() {
        assert_eq!(decode_entities("&#52;0000000"), "40000000");
        assert_eq!(decode_entities("&#x34;0"), "40");
        assert_eq!(decode_entities("&#52&#48x"), "40x");
        assert_eq!(decode_entities("&Tab;&NewLine;9"), "\t\n9");
        assert_eq!(decode_entities("a&lt;b&amp;c&quot;&apos;"), "a<b&c\"'");
        assert_eq!(
            decode_entities("&#0;&#xD800;&#99999999999;"),
            "\u{fffd}\u{fffd}\u{fffd}"
        );
    }

    #[test]
    fn leaves_what_is_not_a_reference_alone() {
        assert_eq!(decode_entities("a & b"), "a & b");
        assert_eq!(decode_entities("&#;&#x;&unknown;&"), "&#;&#x;&unknown;&");
        assert_eq!(decode_entities("&amp"), "&amp");
    }

    #[test]
    fn an_encoded_value_decodes_to_the_text() {
        let text = "a&b \"c\" 'd' <e>\t\n9";
        assert_eq!(decode_entities(&encode_attribute(text)), text);
        assert!(!encode_attribute(text).contains([' ', '"', '\'', '<', '>']));
    }
}
