//! Byte-range edits of the original text. Nothing is re-serialised: the bytes outside the
//! edited ranges come through exactly as written.

use std::borrow::Cow;

/// Replaces `start..end` of the text with `with`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Edit {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) with: Cow<'static, str>,
}

impl Edit {
    pub(super) const fn fixed(start: usize, end: usize, with: &'static str) -> Self {
        Self {
            start,
            end,
            with: Cow::Borrowed(with),
        }
    }

    pub(super) const fn owned(start: usize, end: usize, with: String) -> Self {
        Self {
            start,
            end,
            with: Cow::Owned(with),
        }
    }
}

/// Applies `edits`, which must be sorted by `start`. An edit that overlaps the one before it or
/// does not fall on character boundaries is skipped, so a bug costs a missed rewrite and never a
/// panic or a corrupted character.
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

/// The text of `start..end` with the edits that fall inside it applied.
pub(super) fn apply_within(text: &str, start: usize, end: usize, edits: &[Edit]) -> String {
    let inside: Vec<Edit> = edits
        .iter()
        .filter(|e| e.start >= start && e.end <= end)
        .map(|e| Edit {
            start: e.start - start,
            end: e.end - start,
            with: e.with.clone(),
        })
        .collect();
    apply(text.get(start..end).unwrap_or_default(), &inside)
}
