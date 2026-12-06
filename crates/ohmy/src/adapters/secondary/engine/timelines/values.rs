//! Keyframe values: shorthands expanded into the longhands they set, and the CSS text for a
//! value part way between two keyframes, which the engine then computes.

use style::context::QuirksMode;
use style::properties::parse_style_attribute;
use style::stylesheets::{CssRuleType, UrlExtraData};

/// The longhands `declarations` (`background: #e9eef6; height: 64px`) set, each with its value
/// as the engine serialises it; custom properties too, which a registered type makes
/// interpolable. Properties keyframes ignore (`animation-*`, `transition-*`) and anything the
/// engine rejects are left out.
pub(in crate::adapters::secondary::engine) fn longhands(
    declarations: &str,
    url_data: &UrlExtraData,
) -> Vec<(String, String)> {
    let block = parse_style_attribute(
        declarations,
        url_data,
        None,
        QuirksMode::NoQuirks,
        CssRuleType::Keyframe,
    );
    let mut out = Vec::new();
    for declaration in block.declarations() {
        let name = declaration.id().name().into_owned();
        if name.starts_with("animation") || name.starts_with("transition") {
            continue;
        }
        let mut value = String::new();
        if declaration.to_css(&mut value).is_ok() {
            out.push((name, value));
        }
    }
    out
}

/// How values of a property mix, judged from its computed value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A length or a number: `calc()` interpolates it.
    Numeric,
    /// A colour: `color-mix()` interpolates it.
    Color,
    /// Anything else flips half way.
    Discrete,
}

fn kind(computed: &str) -> Kind {
    let computed = computed.trim();
    let number = |s: &str| s.parse::<f64>().is_ok_and(f64::is_finite);
    if number(computed) || computed.strip_suffix("px").is_some_and(number) {
        Kind::Numeric
    } else if computed.starts_with("rgb") || computed.starts_with("color(") {
        Kind::Color
    } else {
        Kind::Discrete
    }
}

/// The value `t` (0..=1) of the way from `a` to `b`, for a property whose computed value is
/// `computed`: `a` and `b` themselves at the ends, so the end states are exact.
pub(in crate::adapters::secondary::engine) fn mix(
    computed: &str,
    a: &str,
    b: &str,
    t: f64,
) -> String {
    if t <= 0.0 || a == b {
        return a.to_owned();
    }
    if t >= 1.0 {
        return b.to_owned();
    }
    match kind(computed) {
        Kind::Numeric => format!("calc({a} + ({b} - {a}) * {t})"),
        Kind::Color => format!("color-mix(in srgb, {a}, {b} {}%)", t * 100.0),
        Kind::Discrete => discrete(a, b, t),
    }
}

/// `a` for the first half, `b` for the second, as CSS animates what it cannot interpolate.
pub(in crate::adapters::secondary::engine) fn discrete(a: &str, b: &str, t: f64) -> String {
    if t < 0.5 { a } else { b }.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_mix_by_kind_and_hold_their_ends() {
        assert_eq!(
            mix("152px", "152px", "64px", 0.5),
            "calc(152px + (64px - 152px) * 0.5)"
        );
        assert_eq!(mix("152px", "152px", "64px", 1.0), "64px");
        assert_eq!(mix("152px", "152px", "64px", 0.0), "152px");
        assert_eq!(
            mix("rgb(255, 255, 255)", "rgb(255, 255, 255)", "#e9eef6", 0.25),
            "color-mix(in srgb, rgb(255, 255, 255), #e9eef6 25%)"
        );
        assert_eq!(mix("block", "block", "none", 0.4), "block");
        assert_eq!(mix("block", "block", "none", 0.6), "none");
    }
}
