//! `background-clip: text`, found in the source because the style engine drops it.
//!
//! Stylo's servo build only knows `border-box`, `padding-box`, `content-box` and `border-area`
//! for `background-clip`; `text` fails to parse, the declaration is discarded, and the computed
//! value is the default `border-box`. The gradient-text idiom (`color: transparent;
//! background-clip: text`) would then paint a solid gradient over the text it should be cut to.
//! The computed style cannot tell the two cases apart, so the builder looks at the CSS text it
//! can reach: the `<style>` elements of the document and the `style` attributes. A rule whose
//! block declares `background-clip: text` (or `-webkit-background-clip: text`) is matched with
//! its own selector to find the elements it applies to.
//!
//! Limits of this: a stylesheet that reached the engine through `<link>` is not in the tree as
//! text, so a rule in it is not seen; a rule whose selector the engine cannot parse is skipped;
//! the `background` shorthand with a `text` keyword is not read. All of them leave the old
//! behaviour, a painted block.

use std::collections::HashSet;

use blitz_dom::{BaseDocument, NodeId, local_name};

/// The elements whose background is declared to be clipped to text.
pub(super) fn elements(doc: &BaseDocument) -> HashSet<NodeId> {
    let mut found = HashSet::new();
    if let Ok(styles) = doc.query_selector_all("style") {
        for id in styles {
            let Some(node) = doc.get_node(id) else {
                continue;
            };
            let css = node.text_content();
            for selector in selectors(&css) {
                if let Ok(matches) = doc.query_selector_all(&selector) {
                    found.extend(matches);
                }
            }
        }
    }
    if let Ok(styled) = doc.query_selector_all("[style]") {
        for id in styled {
            let declares = doc
                .get_node(id)
                .and_then(|n| n.attr(local_name!("style")))
                .is_some_and(|value| positions(value).next().is_some());
            if declares {
                found.insert(id);
            }
        }
    }
    found
}

/// The selectors of the rules in `css` that declare a clip to text.
fn selectors(css: &str) -> Vec<String> {
    let mut out = Vec::new();
    for at in positions(css) {
        let before = css.get(..at).unwrap_or_default();
        let Some(open) = before.rfind('{') else {
            continue;
        };
        let head = before.get(..open).unwrap_or_default();
        let start = head.rfind(['{', '}', ';']).map_or(0, |i| i + 1);
        let selector = head.get(start..).unwrap_or_default().trim();
        if !selector.is_empty() && !selector.starts_with('@') {
            out.push(selector.to_owned());
        }
    }
    out
}

/// Byte offsets of every `background-clip: text` declaration in `css`, vendor prefix included.
fn positions(css: &str) -> impl Iterator<Item = usize> + '_ {
    let lower = css.to_ascii_lowercase();
    let mut from = 0;
    std::iter::from_fn(move || {
        loop {
            let found = from + lower.get(from..)?.find("background-clip")?;
            from = found + "background-clip".len();
            let rest = lower.get(from..)?.trim_start();
            let Some(value) = rest.strip_prefix(':') else {
                continue;
            };
            let value = value.trim_start();
            let ends = value.get(4..).and_then(|t| t.chars().next());
            if value.starts_with("text")
                && ends.is_none_or(|c| matches!(c, ';' | '}' | '!') || c.is_whitespace())
            {
                return Some(found);
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_with_a_clip_to_text_gives_its_selector() {
        let css = "a{color:red}.hero h1,.t{color:transparent;-webkit-background-clip:text;background-clip : text !important}\
                   @media (min-width:1px){.m{background-clip:text}}.no{background-clip:border-box}.text{background-clip:textual}";
        assert_eq!(selectors(css), [".hero h1,.t", ".hero h1,.t", ".m"]);
    }

    #[test]
    fn a_declaration_at_the_end_of_the_text_counts() {
        assert_eq!(positions("x{background-clip:text").count(), 1);
        assert_eq!(positions("x{background-clip:content-box}").count(), 0);
    }
}
