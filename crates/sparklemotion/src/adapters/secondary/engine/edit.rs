//! Text edits the scans make so that Blitz never sees an input it panics on.
//!
//! The scans find what Blitz cannot handle (an unresolvable URL, an `@import` with no target, a
//! number too large for float layout). They do not reject the document for it; they cut or
//! clamp the offending piece, report it, and let the rest render. An edit is a byte range of the
//! original text and what replaces it; nothing is ever re-serialised, so the bytes outside the
//! ranges come through as they were written.

use std::borrow::Cow;

/// Replaces `start..end` of a text with `with`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Edit {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) with: Cow<'static, str>,
}

impl Edit {
    /// An edit that puts fixed text over `start..end`.
    pub(super) const fn fixed(start: usize, end: usize, with: &'static str) -> Self {
        Self {
            start,
            end,
            with: Cow::Borrowed(with),
        }
    }

    /// An edit that puts computed text over `start..end`.
    pub(super) const fn owned(start: usize, end: usize, with: String) -> Self {
        Self {
            start,
            end,
            with: Cow::Owned(with),
        }
    }
}

/// Applies edits that are sorted by `start` and do not overlap. An edit that is out of order or
/// does not fall on character boundaries is skipped, so a bug in a scan costs a missed edit and
/// never a panic.
pub(super) fn apply(text: &str, edits: &[Edit]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for edit in edits {
        if edit.start < cursor || edit.end < edit.start {
            continue;
        }
        let (Some(before), Some(_)) =
            (text.get(cursor..edit.start), text.get(edit.start..edit.end))
        else {
            continue;
        };
        out.push_str(before);
        out.push_str(&edit.with);
        cursor = edit.end;
    }
    out.push_str(text.get(cursor..).unwrap_or_default());
    out
}

/// Moves each edit `by` bytes later, for text that sits inside a larger one.
pub(super) fn shift(edits: Vec<Edit>, by: usize) -> impl Iterator<Item = Edit> {
    edits.into_iter().map(move |e| Edit {
        start: e.start.saturating_add(by),
        end: e.end.saturating_add(by),
        with: e.with,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_in_order_and_skips_what_does_not_fit() {
        let edits = [
            Edit::fixed(2, 4, "XX"),
            Edit::fixed(3, 5, "overlap"),
            Edit::fixed(6, 99, "past the end"),
            Edit::fixed(6, 7, "Y"),
        ];
        assert_eq!(apply("abcdefghi", &edits), "abXXefYhi");
    }
}
