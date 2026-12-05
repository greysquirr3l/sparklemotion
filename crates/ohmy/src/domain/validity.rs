//! HTML constraint validation: whether a form control's value satisfies its constraints.
//!
//! The adapter reads the control's attributes and value and checks what needs a parser it owns
//! (a `pattern` regular expression, a URL); the rules here are pure.

/// The kinds of control constraint validation distinguishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlKind {
    /// Free text: `text`, `search`, `tel`, `password`, a text area.
    Text,
    /// `type=email`.
    Email,
    /// `type=url`.
    Url,
    /// `type=number` or `type=range`.
    Number,
    /// A check box or radio button.
    Check,
    /// A `<select>`.
    Select,
}

/// What constraint validation needs to know about a control.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlFacts<'a> {
    /// Its kind.
    pub kind: ControlKind,
    /// Its value (for a check box, empty when unchecked).
    pub value: &'a str,
    /// `required`.
    pub required: bool,
    /// For a check box or radio button: it (or, for a radio, its group) is checked.
    pub checked: bool,
    /// `minlength`.
    pub min_length: Option<usize>,
    /// `maxlength`.
    pub max_length: Option<usize>,
    /// `min`.
    pub min: Option<f64>,
    /// `max`.
    pub max: Option<f64>,
    /// `step`, `None` for `any` or absent.
    pub step: Option<f64>,
    /// Whether the value matches `pattern`, `None` when there is no (valid) pattern.
    pub pattern_matches: Option<bool>,
    /// For `type=url`, whether the value parses as an absolute URL.
    pub url_parses: bool,
}

/// Which constraints a value breaks, as in the DOM's `ValidityState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag per ValidityState member, as the DOM names them"
)]
pub struct Validity {
    /// `required` and empty.
    pub value_missing: bool,
    /// Not an email address or URL.
    pub type_mismatch: bool,
    /// Does not match `pattern`.
    pub pattern_mismatch: bool,
    /// Longer than `maxlength`.
    pub too_long: bool,
    /// Shorter than `minlength`.
    pub too_short: bool,
    /// Below `min`.
    pub range_underflow: bool,
    /// Above `max`.
    pub range_overflow: bool,
    /// Off the `step` grid.
    pub step_mismatch: bool,
    /// Not a number in a number field.
    pub bad_input: bool,
}

impl Validity {
    /// True when no constraint is broken.
    #[must_use]
    pub const fn is_valid(self) -> bool {
        !(self.value_missing
            || self.type_mismatch
            || self.pattern_mismatch
            || self.too_long
            || self.too_short
            || self.range_underflow
            || self.range_overflow
            || self.step_mismatch
            || self.bad_input)
    }
}

/// A valid email address in HTML's sense: a local part and a domain of dot-separated labels.
fn is_email(value: &str) -> bool {
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    let local_ok = !local.is_empty()
        && local
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".!#$%&'*+/=?^_`{|}~-".contains(c));
    let label_ok = |label: &str| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    local_ok && domain.split('.').all(label_ok)
}

/// Checks a control's value against its constraints. Lengths count characters, as HTML counts
/// UTF-16 code units for most text; the two agree outside the astral planes.
///
/// ```
/// use ohmy::domain::validity::{ControlFacts, ControlKind, validate};
///
/// let facts = ControlFacts {
///     kind: ControlKind::Email,
///     value: "not-an-address",
///     required: true,
///     checked: false,
///     min_length: None,
///     max_length: None,
///     min: None,
///     max: None,
///     step: None,
///     pattern_matches: None,
///     url_parses: false,
/// };
/// let validity = validate(&facts);
/// assert!(validity.type_mismatch);
/// assert!(!validity.is_valid());
/// ```
#[must_use]
pub fn validate(facts: &ControlFacts<'_>) -> Validity {
    let value = facts.value;
    let empty = value.is_empty();
    let mut v = Validity {
        value_missing: facts.required
            && match facts.kind {
                ControlKind::Check => !facts.checked,
                _ => empty,
            },
        ..Validity::default()
    };
    if empty || facts.kind == ControlKind::Check {
        return v;
    }
    let length = value.encode_utf16().count();
    v.too_long = facts.max_length.is_some_and(|max| length > max);
    v.too_short = facts.min_length.is_some_and(|min| length < min);
    v.pattern_mismatch = facts.pattern_matches == Some(false);
    match facts.kind {
        ControlKind::Email => v.type_mismatch = !value.split(',').all(|a| is_email(a.trim())),
        ControlKind::Url => v.type_mismatch = !facts.url_parses,
        ControlKind::Number => match value.trim().parse::<f64>() {
            Ok(n) if n.is_finite() => {
                v.range_underflow = facts.min.is_some_and(|min| n < min);
                v.range_overflow = facts.max.is_some_and(|max| n > max);
                if let Some(step) = facts.step.filter(|s| *s > 0.0) {
                    let base = facts.min.unwrap_or(0.0);
                    let steps = (n - base) / step;
                    v.step_mismatch = (steps - steps.round()).abs() > 1e-7;
                }
            }
            _ => v.bad_input = true,
        },
        ControlKind::Text | ControlKind::Check | ControlKind::Select => {}
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(kind: ControlKind, value: &str) -> ControlFacts<'_> {
        ControlFacts {
            kind,
            value,
            required: false,
            checked: false,
            min_length: None,
            max_length: None,
            min: None,
            max: None,
            step: None,
            pattern_matches: None,
            url_parses: false,
        }
    }

    #[test]
    fn required_fields_and_boxes_need_a_value() {
        let mut f = facts(ControlKind::Text, "");
        f.required = true;
        assert!(validate(&f).value_missing);
        f.value = "x";
        assert!(validate(&f).is_valid());
        let mut c = facts(ControlKind::Check, "");
        c.required = true;
        assert!(validate(&c).value_missing);
        c.checked = true;
        assert!(validate(&c).is_valid());
    }

    #[test]
    fn lengths_count_characters_and_an_empty_value_breaks_none() {
        let mut f = facts(ControlKind::Text, "日本語");
        f.max_length = Some(2);
        assert!(validate(&f).too_long);
        f.min_length = Some(5);
        f.max_length = None;
        assert!(validate(&f).too_short);
        f.value = "";
        assert!(validate(&f).is_valid(), "an empty optional field is valid");
    }

    #[test]
    fn numbers_check_range_and_step() {
        let mut f = facts(ControlKind::Number, "7");
        f.min = Some(0.0);
        f.max = Some(5.0);
        f.step = Some(2.0);
        let v = validate(&f);
        assert!(v.range_overflow && v.step_mismatch);
        f.value = "4";
        assert!(validate(&f).is_valid());
        f.value = "four";
        assert!(validate(&f).bad_input);
    }

    #[test]
    fn email_addresses() {
        assert!(validate(&facts(ControlKind::Email, "a@b.co")).is_valid());
        assert!(validate(&facts(ControlKind::Email, "a@b")).is_valid());
        assert!(validate(&facts(ControlKind::Email, "a b@c.d")).type_mismatch);
        assert!(validate(&facts(ControlKind::Email, "a@-b.c")).type_mismatch);
    }

    #[test]
    fn a_pattern_and_a_url_come_from_the_caller() {
        let mut f = facts(ControlKind::Url, "nope");
        assert!(validate(&f).type_mismatch);
        f.url_parses = true;
        f.pattern_matches = Some(false);
        let v = validate(&f);
        assert!(!v.type_mismatch && v.pattern_mismatch);
    }
}
