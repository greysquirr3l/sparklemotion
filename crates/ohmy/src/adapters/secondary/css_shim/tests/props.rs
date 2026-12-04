//! Property tests: the shim never panics, never changes CSS it has nothing to rewrite, and
//! changes only the spans it means to.

use proptest::prelude::*;

use super::super::{ShimEnvironment, ShimLimits, shim_declarations, shim_stylesheet};

/// Pieces of CSS that hold nothing the shim rewrites, including the awkward ones: strings,
/// comments, escapes, unbalanced brackets, `url()`, numbers, nesting, at-rules it passes by.
///
/// No piece holds a word the shim rewrites, not even inside a comment or string: neighbouring
/// pieces can end a comment or string early (`/*` then `*` then `/* :open */` closes the first
/// comment and leaves a real `:open`). The unit tests cover triggers inside comments and strings.
fn inert_piece() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "a",
        ".b",
        "#c",
        " ",
        "\n",
        "{",
        "}",
        "(",
        ")",
        "[",
        "]",
        ";",
        ":",
        "::",
        ",",
        ">",
        "+",
        "~",
        "*",
        "&",
        "!important",
        "color: red",
        "margin:0 auto",
        ":hover",
        ":is(",
        ":has(",
        ":not(",
        "::before",
        "::placeholder",
        "\"a:b\"",
        "'x",
        "\"",
        "/* c */",
        "/*",
        "*/",
        "url(a.png)",
        "url(",
        "\\",
        "\\66 ocus",
        "@media (min-width: 1px)",
        "@supports (display: grid)",
        "@layer x",
        "@font-face",
        "@keyframes k",
        "@import \"x\";",
        "from",
        "to",
        "50%",
        "1e9px",
        "--v:",
        "U+0-7F",
        "<!--",
        "-->",
        "@unknown",
        "selector(",
        "(display: block)",
        "not",
        "and",
        "or",
        "calc(1px + 2%)",
        "é",
        "\u{0}",
    ])
}

fn inert_css() -> impl Strategy<Value = String> {
    prop::collection::vec(inert_piece(), 0..64).prop_map(|pieces| pieces.concat())
}

fn env() -> ShimEnvironment {
    ShimEnvironment::default()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn shim_prop_round_trips_css_with_nothing_to_rewrite(css in inert_css()) {
        let out = shim_stylesheet(&css, env(), &ShimLimits::default()).expect("within limits");
        prop_assert_eq!(&out.css, &css);
        prop_assert_eq!(out.rewrites, 0);
        let inline = shim_declarations(&css, env(), &ShimLimits::default()).expect("within limits");
        prop_assert_eq!(&inline.css, &css);
    }

    #[test]
    fn shim_prop_never_panics_on_random_bytes(bytes in prop::collection::vec(any::<u8>(), 0..512)) {
        let css = String::from_utf8_lossy(&bytes);
        let limits = ShimLimits { max_rewrites: 8, max_rules: 8, max_nesting_depth: 6, ..ShimLimits::default() };
        let out = shim_stylesheet(&css, env(), &limits).expect("within limits");
        prop_assert!(out.rewrites <= 8);
        shim_declarations(&css, env(), &limits).expect("within limits");
    }

    #[test]
    fn shim_prop_rewrites_only_inside_the_reported_edits(
        before in inert_css(),
        after in inert_css(),
    ) {
        // A rule the shim must rewrite, between two runs of inert CSS that may leave it inside
        // a string, comment or block. Wherever it lands, the text outside the rewritten
        // pseudo-class is unchanged.
        let css = format!("{before}\n}}}}a:focus-within{{}}[x]:is(.y):focus-within{{}}\n{after}");
        let out = shim_stylesheet(&css, env(), &ShimLimits::default()).expect("within limits");
        let undone = out.css.replace("[data-ohmy-focus-within]", ":focus-within");
        prop_assert_eq!(undone, css);
    }
}

#[test]
fn shim_survives_a_pathological_corpus() {
    let limits = ShimLimits::default();
    let deep_parens = format!(
        "@supports {}(a:b){} {{}}",
        "(".repeat(5000),
        ")".repeat(5000)
    );
    let deep_selectors = format!(
        "a{}:focus-within{} {{}}",
        ":is(".repeat(5000),
        ")".repeat(5000)
    );
    let deep_media = format!(
        "@media {}(hover){} {{}}",
        "(".repeat(5000),
        ")".repeat(5000)
    );
    let huge_list = format!("{}{{}}", "a:focus-within,".repeat(20_000));
    let many_rules = "a:focus-within{}".repeat(60_000);
    let unterminated = "a:focus-within { color: \"red; b { @starting-style { x: url(";
    let huge_number = "a { width: 1e999999999px; accent-color: red }";
    let bad_escapes = "a\\{ \\ b:focus-within\\:{} \\\n c{}";
    for css in [
        deep_parens.as_str(),
        deep_selectors.as_str(),
        deep_media.as_str(),
        huge_list.as_str(),
        many_rules.as_str(),
        unterminated,
        huge_number,
        bad_escapes,
    ] {
        let out = shim_stylesheet(css, env(), &limits).expect("within limits");
        assert!(out.rewrites <= limits.max_rewrites);
    }
    let capped = shim_stylesheet(
        &many_rules,
        env(),
        &ShimLimits {
            max_rules: 10,
            ..limits
        },
    )
    .expect("within limits");
    assert_eq!(capped.rewrites, 10);
}
