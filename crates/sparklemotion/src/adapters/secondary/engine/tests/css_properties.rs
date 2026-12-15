//! The property names `html_document!` and `css!` know, kept equal to the engine's.
//!
//! The macro crate cannot link Stylo, so it carries a copy of the list in
//! `crates/sparklemotion_macros/src/css_properties.rs`. This test builds the list from Stylo's property
//! table, the properties the CSS shim keeps, and the standard properties neither has, and fails
//! when the copy differs. `SPARKLEMOTION_BLESS=1` rewrites it.

use std::collections::BTreeSet;
use std::path::PathBuf;

use style::properties::NonCustomPropertyId;

use crate::adapters::secondary::css_shim::handled_properties;

/// Standard properties that Stylo's servo build does not compile and the shim does not keep.
/// A page may still write them (browsers apply them); the macro must not warn about them.
const STANDARD_ELSEWHERE: &[&str] = &[
    "anchor-name",
    "anchor-scope",
    "animation-range",
    "animation-range-end",
    "animation-range-start",
    "animation-timeline",
    "box-decoration-break",
    "caret-color",
    "content-visibility",
    "font-palette",
    "hyphens",
    "interpolate-size",
    "line-clamp",
    "mask-border",
    "overscroll-behavior",
    "overscroll-behavior-x",
    "overscroll-behavior-y",
    "position-anchor",
    "position-area",
    "position-try",
    "position-try-fallbacks",
    "position-visibility",
    "print-color-adjust",
    "scroll-behavior",
    "scroll-snap-align",
    "scroll-snap-stop",
    "scroll-snap-type",
    "scroll-timeline",
    "scroll-timeline-axis",
    "scroll-timeline-name",
    "scrollbar-color",
    "scrollbar-gutter",
    "scrollbar-width",
    "tab-size",
    "text-decoration-skip-ink",
    "text-emphasis",
    "text-emphasis-color",
    "text-emphasis-position",
    "text-emphasis-style",
    "text-size-adjust",
    "text-underline-position",
    "timeline-scope",
    "touch-action",
    "user-select",
    "view-timeline",
    "view-timeline-axis",
    "view-timeline-inset",
    "view-timeline-name",
    "view-transition-class",
    "view-transition-name",
];

fn known() -> BTreeSet<String> {
    let mut names: BTreeSet<String> = NonCustomPropertyId::iter()
        .map(|id| id.name().to_owned())
        .filter(|name| !name.starts_with('-'))
        .collect();
    names.extend(
        handled_properties()
            .filter(|name| !name.starts_with('-'))
            .map(str::to_owned),
    );
    names.extend(STANDARD_ELSEWHERE.iter().map(|n| (*n).to_owned()));
    names
}

fn render(names: &BTreeSet<String>) -> String {
    let mut out = String::from(
        "//! The CSS property names the compile-time check knows. Generated: do not edit.\n\
         //!\n\
         //! `cargo test -p sparklemotion --features document css_property_list` rebuilds it from the\n\
         //! engine's property table (Stylo), the CSS shim's, and the standard properties neither\n\
         //! has; run it with `SPARKLEMOTION_BLESS=1` to rewrite this file.\n\
         \n\
         /// Known property names, sorted, without vendor prefixes.\n\
         pub(crate) const PROPERTIES: &[&str] = &[\n",
    );
    for name in names {
        out.push_str("    \"");
        out.push_str(name);
        out.push_str("\",\n");
    }
    out.push_str("];\n");
    out
}

#[test]
fn css_property_list_of_the_macros_matches_the_engine() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../sparklemotion_macros/src/css_properties.rs");
    let expected = render(&known());
    if std::env::var("SPARKLEMOTION_BLESS").is_ok_and(|v| v == "1") {
        std::fs::write(&path, &expected).expect("write the property list");
        return;
    }
    let actual = std::fs::read_to_string(&path).expect("read the property list");
    assert!(
        actual == expected,
        "{} is out of date; rerun with SPARKLEMOTION_BLESS=1",
        path.display()
    );
}

#[test]
fn css_property_list_holds_the_common_properties() {
    let names = known();
    for name in [
        "color",
        "display",
        "grid-template-columns",
        "accent-color",
        "scroll-padding-top",
        "view-transition-name",
        "translate",
    ] {
        assert!(names.contains(name), "{name}");
    }
    assert!(!names.contains("colour"));
}
