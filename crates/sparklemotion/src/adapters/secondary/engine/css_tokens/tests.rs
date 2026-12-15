//! The number clamp and the `@import` cut edit real tokens and nothing else.
//!
//! The first table is the corruption a byte scan caused (hex colours, `unicode-range`,
//! identifiers read as numbers). Every row there must come back byte for byte.

#![expect(
    clippy::literal_string_with_formatting_args,
    reason = "inline CSS such as `a{height:1px}` looks like a format argument"
)]

use blitz_traits::net::Url;
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};

use super::{MAX_BLOCK_DEPTH, walk};
use crate::adapters::secondary::engine::css_lengths::{clamp_css_lengths, clamp_css_text};
use crate::adapters::secondary::engine::css_scan::scan_css;
use crate::adapters::secondary::engine::edit::apply;
use crate::adapters::secondary::engine::{LimitKind, Limits};

fn clamp(css: &str) -> String {
    clamp_css_text(css).expect("the text nests shallowly")
}

fn base() -> Url {
    Url::parse("embedded://app/index.html").expect("a base URL")
}

/// Text that holds no number past the bound. The clamp must not change it.
const UNTOUCHED: &[&str] = &[
    // Hex colours whose digits read as exponents or long numbers.
    "color:#9e9e9e",
    "color:#3e2723",
    "color:#8e44ad",
    "color:#1e8449",
    "color:#7e57c2",
    "color:#99999999",
    "color:#e2e8f0",
    "color:#1e293b",
    "color:#8e8e93",
    "color:#1e9e",
    "background:#99999999 url(a.png)",
    "a{color:#9e9e9e;background:#3e2723}",
    // unicode-range, which is an identifier and a number as far as the tokenizer goes.
    "unicode-range:U+2E80-2EFF,U+1E9E",
    "unicode-range: U+0000-00FF, U+0131, U+0152-0153, U+02BB-02BC",
    "unicode-range:u+1e9e",
    "unicode-range:U+4??,U+10FFFF,U+99999999",
    "@font-face{font-family:F;src:url(f.woff2);unicode-range:U+1E9E-1E9F}",
    // Identifiers that end in digits or look like exponents.
    ".col-99999999{width:1px}",
    "@keyframes k1e99{from{opacity:0}to{opacity:1}}",
    "a{font-family:Foo99999999999}",
    "#id99999999999{margin:0}",
    "a.x1e99999{margin:0}",
    "a{--my-var-99999999:red}",
    "a{animation-name:k99999999999}",
    "a{grid-area:row99999999999}",
    "@media screen{.a1e99{margin:0}}",
    // At-rule names and preludes that are not numbers.
    "@font-face{font-family:x}",
    "@supports (display:grid){a{margin:0}}",
    "@layer base99999999999;",
    // Strings, comments and url() bodies.
    "a{content:\"99999999999\"}",
    "a{content:'1e99'}",
    "/* 99999999999px */a{margin:0}",
    "a{margin:0/* 1e99 */}",
    "a{background:url(a99999999999.png)}",
    "a{background:url(\"99999999999\")}",
    "a{background:url( 99999999999 )}",
    "a{background:URL(99999999999)}",
    "a{content:\"/* 99999999999 */\"}",
    // Integers on properties that take integers.
    "a{z-index:2147483647}",
    "a{z-index:-2147483648}",
    "a{order:2147483647}",
    "a{z-index:99999999999999}",
    "a{order:-99999999999999;z-index:5}",
    // Numbers at and under the bound.
    "a{margin:2097152px}",
    "a{margin:-2097152px}",
    "a{width:1e3px;height:1.5e2em}",
    "a{width:0.00000001px}",
    "a{line-height:1e6}",
];

#[test]
fn text_that_holds_no_number_over_the_bound_comes_back_byte_for_byte() {
    for css in UNTOUCHED {
        assert_eq!(clamp(css), *css, "{css}");
        assert!(clamp_css_lengths(css).expect("walks").is_empty(), "{css}");
    }
}

#[test]
fn over_large_lengths_are_clamped_and_keep_their_sign_and_unit() {
    let cases = [
        ("margin-left:-99999999px", "margin-left:-2097152px"),
        ("margin-left:+99999999px", "margin-left:+2097152px"),
        ("margin-left:99999999px", "margin-left:2097152px"),
        ("margin-left:-1e30px", "margin-left:-2097152px"),
        ("padding:1e38px", "padding:2097152px"),
        ("padding:1E38PX", "padding:2097152PX"),
        ("font-size:.5e99em", "font-size:52428em"),
        ("width:99999999%", "width:52428%"),
        ("width:-99999999%", "width:-52428%"),
        ("padding:2097152em", "padding:52428em"),
        ("padding:99999999EM", "padding:52428EM"),
        ("margin:-1e38in", "margin:-21845in"),
        ("margin:99999999pt", "margin:524288pt"),
        ("margin:99999999vw", "margin:52428vw"),
        ("margin:99999999cm", "margin:52428cm"),
        ("margin:99999999Q", "margin:2097152Q"),
        ("margin:99999999deg", "margin:2097152deg"),
        ("line-height:99999999", "line-height:2097152"),
        ("zoom:1e38", "zoom:2097152"),
        (
            "a{margin:-99999999px 99999999px}",
            "a{margin:-2097152px 2097152px}",
        ),
        (
            "width:calc(99999999px + 1px)",
            "width:calc(2097152px + 1px)",
        ),
        ("a{--big:99999999px}", "a{--big:2097152px}"),
        (
            "@media (min-width:99999999px){a{margin:0}}",
            "@media (min-width:2097152px){a{margin:0}}",
        ),
        ("a{margin:2097153px}", "a{margin:2097152px}"),
        ("a{margin:1px 2e30px 3px}", "a{margin:1px 2097152px 3px}"),
        // A float where an integer is expected is not an integer token, so it is clamped.
        ("a{z-index:1e30}", "a{z-index:2097152}"),
        (
            "a{margin:99999999999999999999999999999999999999999px}",
            "a{margin:2097152px}",
        ),
        ("a{margin:1e999px}", "a{margin:2097152px}"),
    ];
    for (css, expected) in cases {
        assert_eq!(clamp(css), expected, "{css}");
    }
}

#[test]
fn an_edit_covers_only_the_digits_of_the_number() {
    let css = "a{margin:-99999999px}";
    let edits = clamp_css_lengths(css).expect("walks");
    assert_eq!(edits.len(), 1);
    let edit = edits.first().expect("one edit");
    assert_eq!(css.get(edit.start..edit.end), Some("99999999"));
}

#[test]
fn a_number_next_to_text_that_is_not_a_number_is_still_found() {
    // The big length follows a hex colour, an identifier and a unicode-range in one rule.
    let css = "a.k99999999999{color:#9e9e9e;margin:99999999px;unicode-range:U+1E9E}";
    assert_eq!(
        clamp(css),
        "a.k99999999999{color:#9e9e9e;margin:2097152px;unicode-range:U+1E9E}"
    );
}

#[test]
fn nesting_past_the_walk_depth_is_refused() {
    let deep = format!(
        "a{{x:{}1{}}}",
        "(".repeat(MAX_BLOCK_DEPTH + 8),
        ")".repeat(MAX_BLOCK_DEPTH + 8)
    );
    let err = walk(&deep, false).expect_err("too deep");
    assert_eq!(err.limit, LimitKind::CssNestingDepth);
    // A hostile run of open brackets must not overflow the stack either.
    let open = "(".repeat(200_000);
    assert!(walk(&open, false).is_err());
    let shallow = "a{x:calc((1px + (2px)))}";
    assert!(walk(shallow, false).is_ok());
}

fn report_edits(css: &str) -> Vec<(String, String)> {
    let report = scan_css(css, &Limits::default(), &base()).expect("scans");
    report
        .edits
        .iter()
        .map(|e| {
            (
                css.get(e.start..e.end).unwrap_or_default().to_owned(),
                e.with.to_string(),
            )
        })
        .collect()
}

#[test]
fn an_import_with_no_usable_target_is_cut_and_nothing_else_is() {
    let css = "@import \"http://[\";a{color:#9e9e9e}";
    assert_eq!(
        report_edits(css),
        [("@import".to_owned(), "@sparklemotion-x".to_owned())]
    );
    let report = scan_css(css, &Limits::default(), &base()).expect("scans");
    let out = apply(css, &report.edits);
    assert_eq!(out, "@sparklemotion-x \"http://[\";a{color:#9e9e9e}");
}

#[test]
fn an_import_is_found_through_escapes_urls_and_comments() {
    let cases = [
        "@import url(http://[);",
        "@import url(\"http://[\");",
        "@import url( 'http://[' );",
        "@import /* c */ \"http://[\";",
        "@IMPORT \"http://[\";",
        "@\\69mport \"http://[\";",
        "@import URL(http://[);",
        "@import \"http://[\" screen and (min-width:99999999px);",
    ];
    for css in cases {
        let edits = report_edits(css);
        let keyword = edits.first().unwrap_or_else(|| panic!("no cut for {css}"));
        assert_eq!(keyword.1, "@sparklemotion-x", "{css}");
        assert!(keyword.0.to_ascii_lowercase().starts_with('@'), "{css}");
    }
}

#[test]
fn an_import_the_base_resolves_is_kept_and_listed() {
    let css = "@import \"a.css\";@import url(b.css);@import url(\"c d.css\");";
    let report = scan_css(css, &Limits::default(), &base()).expect("scans");
    assert_eq!(report.edits.len(), 0);
    assert_eq!(report.imports, ["a.css", "b.css", "c d.css"]);
}

#[test]
fn text_that_looks_like_an_import_but_is_not_one_is_left_alone() {
    let cases = [
        "/* @import \"http://[\"; */a{margin:0}",
        "a{content:\"@import 'http://['\"}",
        "a{content:'@import \"http://[\"'}",
        "a{background:url(@import)}",
        "@importer \"http://[\";",
        "a{--x:@import}",
        "@media print{a{margin:0}}",
        ".import{margin:0}",
        "a[href=\"@import\"]{margin:0}",
    ];
    for css in cases {
        assert!(report_edits(css).is_empty(), "{css}");
    }
}

#[test]
fn a_style_value_is_not_searched_for_imports() {
    let found = walk("@import \"http://[\";width:99999999px", false).expect("walks");
    assert_eq!(found.imports.len(), 0);
    assert_eq!(found.numbers.len(), 1);
}

fn runner(cases: u32) -> TestRunner {
    TestRunner::new(Config {
        cases,
        // A failing case is saved under `proptest-regressions/` and replayed first on the next
        // run, so a flaky counterexample is not lost. Commit that file.
        source_file: Some(file!()),
        ..Config::default()
    })
}

/// A piece of CSS with no number past the bound, built from the shapes that a byte scan
/// misread: hex colours, identifiers with digits, unicode ranges, strings, comments, urls.
fn safe_piece() -> impl Strategy<Value = String> {
    prop_oneof![
        "#[0-9a-fA-F]{3,8}",
        "[a-zA-Z_][a-zA-Z0-9_-]{0,12}",
        "\\.[a-zA-Z][a-zA-Z0-9-]{0,10}",
        "--[a-z][a-z0-9-]{0,8}",
        "@[a-z][a-z0-9-]{0,8}",
        "[Uu]\\+[0-9a-fA-F?]{1,6}(-[0-9a-fA-F]{1,6})?",
        "-?[0-9]{1,6}",
        "-?[0-9]{1,3}\\.[0-9]{1,5}",
        "-?[0-9]{1,3}(px|em|rem|%|vh|deg|s|ms)",
        "-?[0-9]{1,2}e[0-3]px",
        "\"[a-z0-9 ]{0,10}[0-9]{1,15}\"",
        "'[a-z0-9]{0,10}1e99'",
        "/\\*[a-z0-9 ]{0,8}[0-9]{1,15}[a-z0-9 ]{0,8}\\*/",
        "url\\([a-z0-9./]{0,8}[0-9]{1,15}\\)",
        "url\\(\"[a-z0-9./]{0,8}[0-9]{1,15}\"\\)",
        Just("{".to_owned()),
        Just("}".to_owned()),
        Just(";".to_owned()),
        Just(":".to_owned()),
        Just(",".to_owned()),
        Just(" ".to_owned()),
        Just("\n".to_owned()),
        Just("(".to_owned()),
        Just(")".to_owned()),
    ]
}

/// The generated number pieces are at most seven digits, so they are under the bound unless
/// they happen to be larger than 33 554 428. Pieces are filtered so that none is.
fn under_bound(css: &str) -> bool {
    !css.is_empty() && clamp_css_lengths(css).is_ok_and(|edits| edits.is_empty())
}

#[test]
fn generated_css_made_of_safe_tokens_comes_back_byte_for_byte() {
    let strategy =
        proptest::collection::vec(safe_piece(), 1..40).prop_map(|pieces| pieces.join(" "));
    runner(2000)
        .run(&strategy, |css| {
            // The numbers generated here stay under every bound (`-?[0-9]{1,6}` is at most 999 999,
            // and the em and percent pieces at most 999), so the clamp must find no edit.
            prop_assert!(under_bound(&css), "an edit was made to {css:?}");
            prop_assert_eq!(clamp_css_text(&css).expect("walks"), css);
            Ok(())
        })
        .expect("safe CSS is untouched");
}

#[test]
fn a_big_number_among_safe_tokens_is_the_only_thing_that_changes() {
    let big = prop_oneof![
        "[1-9][0-9]{8,20}",
        "[1-9]e[3-9][0-9]",
        "[1-9]\\.[0-9]{1,3}e[1-9][0-9]",
    ];
    let unit = prop_oneof![Just(""), Just("px"), Just("em"), Just("%"), Just("vw")];
    let sign = prop_oneof![Just(""), Just("-"), Just("+")];
    let strategy = (
        proptest::collection::vec(safe_piece(), 0..10).prop_map(|p| p.join(" ")),
        sign,
        big,
        unit,
        proptest::collection::vec(safe_piece(), 0..10).prop_map(|p| p.join(" ")),
    );
    runner(2000)
        .run(&strategy, |(before, sign, big, unit, after)| {
            // The separators keep the big number a token of its own.
            let css = format!("{before};a{{margin:{sign}{big}{unit};}}{after}");
            let bound = super::bound_for(unit).text;
            let expected = format!("{before};a{{margin:{sign}{bound}{unit};}}{after}");
            prop_assert_eq!(clamp_css_text(&css).expect("walks"), expected);
            Ok(())
        })
        .expect("only the big number changes");
}

#[test]
fn imports_and_big_numbers_in_one_sheet_get_both_edits() {
    let css = "@import ''; @import 'b.css'; p{padding:1e38px;zoom:1e38;color:red}";
    let report = scan_css(css, &Limits::default(), &base()).expect("scans");
    assert_eq!(
        apply(css, &report.edits),
        "@sparklemotion-x ''; @import 'b.css'; p{padding:2097152px;zoom:2097152;color:red}"
    );
    assert_eq!(report.imports, ["b.css"]);
}
