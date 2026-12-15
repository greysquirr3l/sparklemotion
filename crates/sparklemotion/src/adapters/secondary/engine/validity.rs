//! Constraint validation of form controls.
//!
//! The rules are the domain's (`domain::validity`); here the control's attributes and value are
//! read, its `pattern` compiled and its URL parsed. Stylo's servo build matches none of `:valid`,
//! `:invalid`, `:required` and `:optional`, so `form_state` sets the CSS shim's mirror attributes
//! from this on every resolve that follows a change.

use blitz_traits::net::Url;

use crate::domain::ids::NodeId;
use crate::domain::validity::{ControlFacts, ControlKind, Validity, validate};

use super::document::EngineDocument;

/// The largest compiled `pattern` accepted; a bigger one is ignored.
const PATTERN_LIMIT: usize = 1 << 16;

/// Whether `value` matches the HTML `pattern` (anchored to the whole value). `None` for a pattern
/// that does not compile here, which HTML also ignores.
fn pattern_matches(pattern: &str, value: &str) -> Option<bool> {
    regex::RegexBuilder::new(&format!("^(?:{pattern})$"))
        .size_limit(PATTERN_LIMIT)
        .build()
        .ok()
        .map(|re| re.is_match(value))
}

impl EngineDocument {
    fn number_attr(&self, node: NodeId, name: &str) -> Option<f64> {
        self.attribute(node, name)
            .ok()
            .flatten()
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
    }

    fn length_attr(&self, node: NodeId, name: &str) -> Option<usize> {
        self.attribute(node, name)
            .ok()
            .flatten()
            .and_then(|v| v.trim().parse::<usize>().ok())
    }

    /// The value a form control submits: a text field's text, a check box's or radio button's
    /// `value` (`on` by default) when checked, a select's chosen option's value, or the `value`
    /// attribute. `None` for a box that is not checked and for anything that is not a control.
    #[must_use]
    pub fn control_value(&self, node: NodeId) -> Option<String> {
        if let Some(secret) = self.secrets.get(node) {
            return Some(secret.to_owned());
        }
        if let Some(field) = self.text_field(node) {
            return Some(field.value);
        }
        if self
            .matches(node, "input[type=checkbox], input[type=radio]")
            .unwrap_or(false)
        {
            let checked = self
                .has_state(node, crate::domain::element_state::ElementState::Checked)
                .unwrap_or(false);
            return checked.then(|| {
                self.attribute(node, "value")
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| "on".to_owned())
            });
        }
        if self.matches(node, "select").unwrap_or(false) {
            let options = self.query_selector_all("option").unwrap_or_default();
            let mine: Vec<NodeId> = options
                .into_iter()
                .filter(|o| {
                    let mut current = self.parent_element(*o);
                    while let Some(p) = current {
                        if p == node {
                            return true;
                        }
                        current = self.parent_element(p);
                    }
                    false
                })
                .collect();
            let chosen = mine
                .iter()
                .rev()
                .find(|o| self.attribute(**o, "selected").ok().flatten().is_some())
                .or_else(|| mine.first())?;
            return self
                .attribute(*chosen, "value")
                .ok()
                .flatten()
                .or_else(|| self.text_content(*chosen).ok().map(|t| t.trim().to_owned()));
        }
        if self.matches(node, "input").unwrap_or(false) {
            let value = self
                .attribute(node, "value")
                .ok()
                .flatten()
                .unwrap_or_default();
            return Some(
                if self.matches(node, "input[type=range]").unwrap_or(false) && value.is_empty() {
                    let (min, max) = (
                        self.number_attr(node, "min").unwrap_or(0.0),
                        self.number_attr(node, "max").unwrap_or(100.0),
                    );
                    format!("{}", f64::midpoint(min, max))
                } else {
                    value
                },
            );
        }
        None
    }

    /// The constraint validity of a form control, or `None` for anything that is not one or is
    /// barred from validation (disabled, read-only, a button, a hidden input).
    #[must_use]
    pub fn validity(&self, node: NodeId) -> Option<Validity> {
        let control = "input:not([type=hidden]):not([type=submit]):not([type=button]):not([type=reset]):not([type=image]), textarea, select";
        if !self.matches(node, control).unwrap_or(false)
            || self.matches(node, ":disabled").unwrap_or(false)
            || self.attribute(node, "readonly").ok().flatten().is_some()
        {
            return None;
        }
        let kind = self
            .attribute(node, "type")
            .ok()
            .flatten()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let kind = if self.matches(node, "select").unwrap_or(false) {
            ControlKind::Select
        } else {
            match kind.as_str() {
                "email" => ControlKind::Email,
                "url" => ControlKind::Url,
                "number" | "range" => ControlKind::Number,
                "checkbox" | "radio" => ControlKind::Check,
                _ => ControlKind::Text,
            }
        };
        let value = self.control_value(node).unwrap_or_default();
        let checked = match kind {
            ControlKind::Check => self.group_checked(node),
            _ => false,
        };
        let pattern = self.attribute(node, "pattern").ok().flatten();
        let facts = ControlFacts {
            kind,
            value: &value,
            required: self.attribute(node, "required").ok().flatten().is_some(),
            checked,
            min_length: self.length_attr(node, "minlength"),
            max_length: self.length_attr(node, "maxlength"),
            min: self.number_attr(node, "min"),
            max: self.number_attr(node, "max"),
            step: self.number_attr(node, "step"),
            pattern_matches: pattern.and_then(|p| pattern_matches(&p, &value)),
            url_parses: Url::parse(&value).is_ok(),
        };
        Some(validate(&facts))
    }

    /// The value an `<input type=number>` takes one step up or down (see
    /// [`step_number`](crate::domain::validity::step_number)), or `None` for anything else and
    /// for a field that is disabled or read-only.
    #[must_use]
    pub fn stepped_value(&self, node: NodeId, up: bool) -> Option<String> {
        let number = self
            .attribute(node, "type")
            .ok()
            .flatten()
            .is_some_and(|t| t.trim().eq_ignore_ascii_case("number"));
        if !number
            || !self.is_text_field(node)
            || self.matches(node, ":disabled").unwrap_or(false)
            || self.attribute(node, "readonly").ok().flatten().is_some()
        {
            return None;
        }
        let value = self.control_value(node).unwrap_or_default();
        Some(crate::domain::validity::step_number(
            &value,
            self.number_attr(node, "min"),
            self.number_attr(node, "max"),
            self.number_attr(node, "step"),
            up,
        ))
    }

    /// For a radio button, whether any button of its group is checked; for a check box, itself.
    fn group_checked(&self, node: NodeId) -> bool {
        use crate::domain::element_state::ElementState::Checked;
        let own = self.has_state(node, Checked).unwrap_or(false);
        if own || !self.matches(node, "input[type=radio]").unwrap_or(false) {
            return own;
        }
        let Some(name) = self.attribute(node, "name").ok().flatten() else {
            return false;
        };
        self.query_selector_all("input[type=radio]")
            .unwrap_or_default()
            .into_iter()
            .filter(|n| self.attribute(*n, "name").ok().flatten().as_deref() == Some(name.as_str()))
            .any(|n| self.has_state(n, Checked).unwrap_or(false))
    }
}

#[cfg(test)]
mod tests {
    use super::pattern_matches;

    #[test]
    fn patterns_match_the_whole_value_and_bad_ones_are_ignored() {
        assert_eq!(pattern_matches("[a-z]+", "abc"), Some(true));
        assert_eq!(pattern_matches("[a-z]+", "abc1"), Some(false));
        assert_eq!(pattern_matches("(", "x"), None);
    }
}

#[cfg(test)]
mod state_tests {
    use crate::adapters::secondary::engine::{EngineDocument, EngineOptions};

    #[test]
    fn a_required_empty_field_is_missing_its_value() {
        let mut doc = EngineDocument::from_html("<input id=a required>", EngineOptions::default())
            .expect("parses");
        doc.resolve(0.0).expect("resolves");
        let a = doc.element_by_id("a").expect("exists");
        let v = doc.validity(a).expect("a control");
        assert!(v.value_missing);
    }
}
