//! Text edits the scans make so that Blitz never sees an input it panics on.
//!
//! The scans find what Blitz cannot handle (an unresolvable URL, an `@import` with no target).
//! They do not reject the document for it; they cut the offending piece out, report it, and let
//! the rest render.

/// Replaces `start..end` of a text with `with`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Edit {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) with: &'static str,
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
        out.push_str(edit.with);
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
            Edit {
                start: 2,
                end: 4,
                with: "XX",
            },
            Edit {
                start: 3,
                end: 5,
                with: "overlap",
            },
            Edit {
                start: 6,
                end: 99,
                with: "past the end",
            },
            Edit {
                start: 6,
                end: 7,
                with: "Y",
            },
        ];
        assert_eq!(apply("abcdefghi", &edits), "abXXefYhi");
    }
}
