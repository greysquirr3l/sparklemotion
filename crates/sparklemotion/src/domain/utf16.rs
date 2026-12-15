//! Offsets between UTF-8 (Rust strings, the engine) and UTF-16 code units (the OS input method).
//!
//! The IME speaks UTF-16 offsets. Every conversion is checked: an offset past the end, or one
//! that splits a character, is clamped to the nearest character boundary at or before it, and
//! no string is sliced by a raw index.

use std::ops::Range;

/// The UTF-8 byte offset of `utf16` code units into `text`, at a character boundary. An offset
/// inside a surrogate pair or past the end lands on the boundary before it.
///
/// ```
/// use sparklemotion::domain::utf16::byte_offset;
///
/// let text = "a😀b"; // the emoji is 4 bytes and 2 UTF-16 code units
/// assert_eq!(byte_offset(text, 1), 1);
/// assert_eq!(byte_offset(text, 2), 1, "inside the pair");
/// assert_eq!(byte_offset(text, 3), 5);
/// assert_eq!(byte_offset(text, 99), text.len());
/// ```
#[must_use]
pub fn byte_offset(text: &str, utf16: usize) -> usize {
    let mut units = 0_usize;
    for (byte, ch) in text.char_indices() {
        let next = units.saturating_add(ch.len_utf16());
        if next > utf16 {
            return byte;
        }
        units = next;
    }
    text.len()
}

/// The number of UTF-16 code units before byte `byte` of `text`; a byte inside a character
/// counts from the start of that character.
///
/// ```
/// use sparklemotion::domain::utf16::utf16_offset;
///
/// assert_eq!(utf16_offset("日本語", 3), 1);
/// assert_eq!(utf16_offset("a😀b", 5), 3);
/// assert_eq!(utf16_offset("a😀b", 3), 1, "inside the emoji");
/// ```
#[must_use]
pub fn utf16_offset(text: &str, byte: usize) -> usize {
    text.char_indices()
        .take_while(|(at, ch)| at.saturating_add(ch.len_utf8()) <= byte)
        .map(|(_, ch)| ch.len_utf16())
        .fold(0_usize, usize::saturating_add)
}

/// A UTF-16 range as a UTF-8 byte range, both ends on character boundaries, start before end.
#[must_use]
pub fn byte_range(text: &str, utf16: &Range<usize>) -> Range<usize> {
    let (a, b) = (byte_offset(text, utf16.start), byte_offset(text, utf16.end));
    a.min(b)..a.max(b)
}

/// A UTF-8 byte range as a UTF-16 range.
#[must_use]
pub fn utf16_range(text: &str, bytes: &Range<usize>) -> Range<usize> {
    utf16_offset(text, bytes.start)..utf16_offset(text, bytes.end)
}

/// The text of a UTF-16 range, never splitting a character.
#[must_use]
pub fn slice<'a>(text: &'a str, utf16: &Range<usize>) -> &'a str {
    let bytes = byte_range(text, utf16);
    text.get(bytes).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn mixed_scripts_slice_on_character_boundaries() {
        let text = "Hi 日本 😀!";
        assert_eq!(slice(text, &(3..5)), "日本");
        assert_eq!(slice(text, &(6..8)), "😀");
        assert_eq!(slice(text, &(6..7)), "", "half a surrogate pair is nothing");
        assert_eq!(utf16_range(text, &(3..9)), 3..5);
    }

    proptest! {
        // Converting a UTF-16 offset to bytes and back never moves forward, lands on a char
        // boundary, and is exact at boundaries.
        #[test]
        fn conversions_round_trip(text in "[a-zé日本語😀🇯🇵]{0,12}", at in 0_usize..40) {
            let byte = byte_offset(&text, at);
            prop_assert!(text.is_char_boundary(byte));
            let back = utf16_offset(&text, byte);
            prop_assert!(back <= at);
            prop_assert_eq!(byte_offset(&text, back), byte);
            let total = text.encode_utf16().count();
            prop_assert_eq!(utf16_offset(&text, text.len()), total);
        }
    }
}
