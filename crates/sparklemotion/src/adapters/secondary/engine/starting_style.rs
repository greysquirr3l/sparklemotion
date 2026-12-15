//! `@starting-style`: the values an element transitions from when it first gets a style, as it
//! is inserted or stops being `display: none`.
//!
//! The engine parses `@starting-style` and never applies it, so the CSS shim takes the rules
//! out and Sparklemotion adds them back as one generated stylesheet in which each rule only matches an
//! element carrying `data-sparklemotion-starting` (through `:where()`, which adds no specificity).
//! Their `@media`, `@supports` and `@layer` headers stay around them, so the engine decides the
//! conditions and the cascade. When the document changed since the last resolve, the elements
//! the rules match that are appearing are marked for one cascade, then unmarked for a second at
//! the same time: the engine sees their style change from the starting values and starts the
//! transitions there.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::adapters::secondary::css_shim::{ExtractedKind, ExtractedRule};
use crate::domain::ids::NodeId;

use super::document::EngineDocument;
use super::error::EngineError;

/// The attribute that marks an element for its starting style.
const MARK: &str = "data-sparklemotion-starting";

/// The generated stylesheet, and which elements the starting-style rules matched.
#[derive(Debug, Default)]
pub(super) struct StartingState {
    /// The `<style>` element holding the generated rules, and its text.
    sheet: Option<(NodeId, String)>,
    /// The selectors of the rules, to find the elements they may apply to.
    selectors: Vec<String>,
    /// Elements those selectors matched that were displayed after the last resolve.
    displayed: BTreeSet<NodeId>,
    /// Elements marked for the resolve under way.
    marked: Vec<NodeId>,
}

impl StartingState {
    /// Forgets nodes that are leaving the tree.
    pub(super) fn forget(&mut self, ids: &BTreeSet<NodeId>) {
        self.displayed.retain(|n| !ids.contains(n));
        self.marked.retain(|n| !ids.contains(n));
    }

    /// True when it keeps nothing per node.
    pub(super) fn is_empty(&self) -> bool {
        self.displayed.is_empty() && self.marked.is_empty()
    }
}

/// One style rule's selector from its path of nested rules: each inner selector is relative to
/// the one around it (`&` stands for it, else it is a descendant).
fn nested(path: &[String]) -> Option<String> {
    let mut out: Option<String> = None;
    for selector in path {
        out = Some(match out {
            None => selector.clone(),
            Some(outer) if selector.contains('&') => {
                selector.replace('&', &format!(":is({outer})"))
            }
            Some(outer) => format!(":is({outer}) :is({selector})"),
        });
    }
    out
}

/// The generated stylesheet for `rules`, and the selector of each rule in it.
fn generated(rules: &[ExtractedRule]) -> (String, Vec<String>) {
    let mut css = String::new();
    let mut selectors = Vec::new();
    for rule in rules {
        if rule.kind != ExtractedKind::StartingStyle {
            continue;
        }
        for style in &rule.styles {
            let Some(selector) = nested(&style.selectors) else {
                continue;
            };
            let mut block = format!(":is({selector}):where([{MARK}]){{");
            for d in &style.declarations {
                let important = if d.important { " !important" } else { "" };
                // Writing to a String cannot fail.
                let _ignored = write!(block, "{}:{}{important};", d.name, d.value);
            }
            block.push('}');
            for condition in rule.conditions.iter().rev() {
                block = format!("{condition}{{{block}}}");
            }
            css.push_str(&block);
            selectors.push(selector);
        }
    }
    (css, selectors)
}

impl EngineDocument {
    /// Brings the generated stylesheet up to date and marks the elements that are appearing.
    /// True when it marked any, so the resolve runs a second cascade without the marks.
    pub(super) fn mark_starting(&mut self) -> Result<bool, EngineError> {
        let rules = self.css_extracted_rules();
        let (css, selectors) = generated(&rules);
        let Some(state) = self.shim.as_mut() else {
            return Ok(false);
        };
        let current = state.starting.sheet.as_ref().map(|(_, text)| text.as_str());
        if current != Some(css.as_str()) && !(current.is_none() && css.is_empty()) {
            let existing = state.starting.sheet.as_ref().map(|(node, _)| *node);
            let node = match existing {
                Some(node) => {
                    self.set_text(node, &css)?;
                    node
                }
                None => self.add_stylesheet(&css)?,
            };
            if let Some(state) = self.shim.as_mut() {
                state.starting.sheet = Some((node, css));
                state.starting.selectors = selectors;
            }
        }
        let Some(state) = self.shim.as_ref() else {
            return Ok(false);
        };
        let mut appearing = Vec::new();
        for selector in &state.starting.selectors {
            for node in self.query_selector_all(selector).unwrap_or_default() {
                let styled = self
                    .element(node)
                    .is_ok_and(|n| n.primary_styles().is_some());
                if (!styled || !state.starting.displayed.contains(&node))
                    && !appearing.contains(&node)
                {
                    appearing.push(node);
                }
            }
        }
        for node in &appearing {
            self.set_attribute(*node, MARK, "")?;
        }
        let any = !appearing.is_empty();
        if let Some(state) = self.shim.as_mut() {
            state.starting.marked = appearing;
        }
        Ok(any)
    }

    /// The elements marked for the resolve under way.
    pub(super) fn starting_marked(&self) -> Vec<NodeId> {
        self.shim
            .as_ref()
            .map_or_default(|s| s.starting.marked.clone())
    }

    /// Takes the marks off again.
    pub(super) fn unmark_starting(&mut self) -> Result<(), EngineError> {
        let marked = self
            .shim
            .as_mut()
            .map_or_default(|s| std::mem::take(&mut s.starting.marked));
        for node in marked {
            self.remove_attribute(node, MARK)?;
        }
        Ok(())
    }

    /// Remembers which elements the starting-style rules match are displayed now, so the next
    /// resolve knows which are appearing.
    pub(super) fn record_displayed(&mut self) {
        let Some(state) = self.shim.as_ref() else {
            return;
        };
        let mut displayed = BTreeSet::new();
        for selector in &state.starting.selectors {
            for node in self.query_selector_all(selector).unwrap_or_default() {
                if self.is_displayed(node) {
                    displayed.insert(node);
                }
            }
        }
        if let Some(state) = self.shim.as_mut() {
            state.starting.displayed = displayed;
        }
    }

    /// True when neither the element nor an ancestor is `display: none`.
    fn is_displayed(&self, node: NodeId) -> bool {
        let mut at = Some(node);
        while let Some(element) = at {
            match self.computed_style(element, "display") {
                Ok(display) if display != "none" => {}
                _ => return false,
            }
            at = self.parent_element(element);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::secondary::css_shim::{
        ExtractedDeclaration, ExtractedStyle, SourceLocation,
    };

    fn style(selectors: &[&str], declarations: &[(&str, &str)]) -> ExtractedStyle {
        ExtractedStyle {
            selectors: selectors.iter().map(|s| (*s).to_owned()).collect(),
            declarations: declarations
                .iter()
                .map(|(name, value)| ExtractedDeclaration {
                    name: (*name).to_owned(),
                    value: (*value).to_owned(),
                    important: false,
                })
                .collect(),
            location: SourceLocation::of("", 0),
        }
    }

    #[test]
    fn rules_keep_their_conditions_and_nesting_and_add_no_specificity() {
        let rules = [ExtractedRule {
            kind: ExtractedKind::StartingStyle,
            conditions: vec!["@media (min-width: 1px)".to_owned()],
            styles: vec![
                style(&["#t"], &[("opacity", "0")]),
                style(&[".a", "&.b"], &[("scale", "0.5")]),
                style(&[".a", "p"], &[("color", "red")]),
                style(&[], &[("opacity", "0")]),
            ],
            location: SourceLocation::of("", 0),
        }];
        let (css, selectors) = generated(&rules);
        assert_eq!(selectors, ["#t", ":is(.a).b", ":is(.a) :is(p)"]);
        assert_eq!(
            css,
            "@media (min-width: 1px){:is(#t):where([data-sparklemotion-starting]){opacity:0;}}\
             @media (min-width: 1px){:is(:is(.a).b):where([data-sparklemotion-starting]){scale:0.5;}}\
             @media (min-width: 1px){:is(:is(.a) :is(p)):where([data-sparklemotion-starting]){color:red;}}"
        );
    }
}
