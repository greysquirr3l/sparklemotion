//! Property tests: random HTML and CSS never panic, and the pre-parse scan never rejects a
//! well-formed document that fits the limits.
//!
//! proptest runs on stable. Case counts are small for the tests that build a whole document,
//! because each case parses and lays out a page.

use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};

use super::support::{MapLoader, base, options};
use crate::adapters::secondary::engine::css_scan::scan_css;
use crate::adapters::secondary::engine::dom_check::tree_stats;
use crate::adapters::secondary::engine::html_scan::scan_html;
use crate::adapters::secondary::engine::{
    EngineDocument, EngineError, EngineOptions, LimitKind, Limits,
};

pub(in crate::adapters::secondary::engine) fn runner(cases: u32) -> TestRunner {
    // `PROPTEST_CASES` wins, so a long one-off run needs no edit.
    let cases = std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(cases);
    TestRunner::new(Config {
        cases,
        // A failing case is saved under `proptest-regressions/` and replayed first on the next
        // run, so a counterexample that turns up once in a hundred runs is not lost. Commit
        // that file. `PROPTEST_CASES` overrides the count for a long one-off run.
        source_file: Some(file!()),
        ..Config::default()
    })
}

/// Pieces that make HTML interesting to a tokenizer: tags that nest, tags the parser repairs,
/// raw-text elements, comments, entities, and cut-off syntax.
pub(in crate::adapters::secondary::engine) fn html_piece() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("<div>".to_owned()),
        Just("</div>".to_owned()),
        Just("<p>".to_owned()),
        Just("<table>".to_owned()),
        Just("<tr><td>".to_owned()),
        Just("<li>".to_owned()),
        Just("<a href='x.html' class=\"c d\">".to_owned()),
        Just("<img src=a.png alt=x>".to_owned()),
        Just("<img src='javascript:1'>".to_owned()),
        Just("<style>".to_owned()),
        Just("</style>".to_owned()),
        Just("<script>".to_owned()),
        Just("</script>".to_owned()),
        Just("<svg><g>".to_owned()),
        Just("<iframe srcdoc='&lt;b&gt;x'>".to_owned()),
        // What crashed Blitz, Stylo and Parley before the scans cut it out: URLs that do not
        // resolve, imports with no target, numbers that overflow, and table spans.
        Just("<img src='http://['>".to_owned()),
        Just("<img src=http://[::1>".to_owned()),
        Just("<link rel=stylesheet href='http://a:99999/x'>".to_owned()),
        Just("<a href='https://exa mple.com/x'>".to_owned()),
        Just("<link rel=stylesheet href='\\\\host\\share\\a.css'>".to_owned()),
        Just("<style>@import '';</style>".to_owned()),
        Just("<style>@import url( );".to_owned()),
        Just("<td rowspan=65534 colspan=1000>".to_owned()),
        Just("<td colspan=99999999999 rowspan=0>".to_owned()),
        Just("<div style='padding:1e38px;zoom:1e38'>".to_owned()),
        Just("<p style='font-size:1e39px;line-height:3.4e38;margin:-1e38px'>".to_owned()),
        Just("<div/>".to_owned()),
        // Long runs, which only matter once they are repeated.
        Just("<div/>".repeat(40)),
        Just("<span>x </span>".repeat(200)),
        Just("<td rowspan=2 colspan=300>".repeat(5)),
        Just("<select><option>".to_owned()),
        Just("<!--".to_owned()),
        Just("-->".to_owned()),
        // How a comment can start and end: abrupt closes, `--!>`, dashes, a bang, a nested
        // opener, and the declarations and bogus comments that share the `<!` prefix.
        Just("<!-->".to_owned()),
        Just("<!--->".to_owned()),
        Just("<!---->".to_owned()),
        Just("--!>".to_owned()),
        Just("--".to_owned()),
        Just("-".to_owned()),
        Just("!".to_owned()),
        Just("<!-- a -- b -->".to_owned()),
        Just("<!-- <!-- ".to_owned()),
        Just("<!-- <!-->".to_owned()),
        Just("<!-".to_owned()),
        Just("<![CDATA[".to_owned()),
        Just("]]>".to_owned()),
        Just("<!doctype".to_owned()),
        Just("<!DOCTYPE html PUBLIC \"x>".to_owned()),
        Just("<?php ?>".to_owned()),
        Just("<?".to_owned()),
        Just("</".to_owned()),
        Just("</ x>".to_owned()),
        Just("</3 >".to_owned()),
        Just("</>".to_owned()),
        Just("</div ".to_owned()),
        // Contexts that change what a tag or a comment means: foreign content, raw text,
        // and the elements whose content is text.
        Just("<svg>".to_owned()),
        Just("</svg>".to_owned()),
        Just("<math>".to_owned()),
        Just("</math>".to_owned()),
        Just("<svg><style>".to_owned()),
        Just("<svg><script>".to_owned()),
        Just("<textarea>".to_owned()),
        Just("</textarea>".to_owned()),
        Just("<title>".to_owned()),
        Just("</title>".to_owned()),
        Just("<noscript>".to_owned()),
        Just("</noscript>".to_owned()),
        Just("<xmp>".to_owned()),
        Just("<plaintext>".to_owned()),
        Just("<iframe>".to_owned()),
        Just("<noembed>".to_owned()),
        Just("<noframes>".to_owned()),
        Just("<template>".to_owned()),
        Just("<script><!--<script>".to_owned()),
        Just("</script ".to_owned()),
        Just("<foreignObject>".to_owned()),
        Just("<!doctype html>".to_owned()),
        Just("&amp;&#x41;&bogus;".to_owned()),
        Just("<".to_owned()),
        Just(">".to_owned()),
        Just("=".to_owned()),
        Just("\"".to_owned()),
        Just("'".to_owned()),
        Just("/".to_owned()),
        Just("\0".to_owned()),
        "[ -~]{0,12}",
        any::<String>(),
    ]
}

pub(in crate::adapters::secondary::engine) fn css_piece() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("a".to_owned()),
        Just(" ".to_owned()),
        Just(".b".to_owned()),
        Just("#c".to_owned()),
        Just(">".to_owned()),
        Just("{".to_owned()),
        Just("}".to_owned()),
        Just(";".to_owned()),
        Just(":".to_owned()),
        Just(":is(".to_owned()),
        Just("(".to_owned()),
        Just(")".to_owned()),
        Just(",".to_owned()),
        Just("[x=\"y\"]".to_owned()),
        Just("'".to_owned()),
        Just("\"".to_owned()),
        Just("/*".to_owned()),
        Just("*/".to_owned()),
        Just("\\".to_owned()),
        Just("@import url(x.css);".to_owned()),
        Just("@import '';".to_owned()),
        Just("@import url( );".to_owned()),
        Just("@import url('http://[');".to_owned()),
        Just("@import 'h\\74tp://[';".to_owned()),
        Just("padding:1e38px;zoom:1e38;".to_owned()),
        Just("font-size:1e39px;line-height:3.4e38".to_owned()),
        Just("width:calc(1e38px*1e38);margin:-1e400px".to_owned()),
        Just("a{padding:1e38px}".repeat(20)),
        Just("@media screen{".to_owned()),
        Just("@font-face{font-family:F;src:url(f.ttf)}".to_owned()),
        Just("url(".to_owned()),
        Just("height:10px".to_owned()),
        Just("color:red!important".to_owned()),
        Just("var(--x,".to_owned()),
        "[ -~]{0,12}",
        any::<String>(),
    ]
}

pub(in crate::adapters::secondary::engine) fn soup(
    piece: impl Strategy<Value = String>,
    max: usize,
) -> impl Strategy<Value = String> {
    prop::collection::vec(piece, 0..max).prop_map(|parts| parts.concat())
}

/// A limits set tight enough that random input often trips it.
pub(in crate::adapters::secondary::engine) fn tight() -> Limits {
    Limits::default()
        .with_limit(LimitKind::DomDepth, 12)
        .with_limit(LimitKind::NodeCount, 60)
        .with_limit(LimitKind::AttributeCount, 6)
        .with_limit(LimitKind::StylesheetBytes, 400)
        .with_limit(LimitKind::SelectorComplexity, 12)
        .with_limit(LimitKind::CssNestingDepth, 4)
        .with_limit(LimitKind::CssRules, 12)
}

#[test]
fn hardening_prop_random_html_never_panics() {
    let loader = MapLoader::new([
        ("/a.png", b"not an image".to_vec()),
        ("/f.ttf", vec![0; 40]),
    ]);
    runner(64)
        .run(&soup(html_piece(), 40), |html| {
            for limits in [Limits::default(), tight()] {
                match EngineDocument::from_html(&html, options(&loader, limits)) {
                    Ok(mut doc) => {
                        doc.resolve(0.0).expect("resolve");
                        let _ = doc.take_resource_errors();
                        let _ = doc.layout_snapshot();
                    }
                    Err(EngineError::LimitExceeded {
                        limit: _,
                        observed: _,
                        max: _,
                    }) => {}
                    Err(other) => prop_assert!(false, "unexpected error {other}"),
                }
            }
            Ok(())
        })
        .expect("no case panicked");
}

/// Comment openers and closers, and a payload Blitz panics on unless the scan cuts it out. The
/// scan and the parser must agree on where every comment ends, or the parser builds the payload
/// the scan skipped.
fn comment_soup() -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        Just("<!--"),
        Just("<!-->"),
        Just("<!--->"),
        Just("-->"),
        Just("--!>"),
        Just("--"),
        Just("-"),
        Just("!"),
        Just(">"),
        Just("<"),
        Just("<!"),
        Just("<!-"),
        Just("<![CDATA["),
        Just("<?"),
        Just("</"),
        Just(" "),
        Just("x"),
        Just("<svg>"),
        Just("<math>"),
        Just("<script>"),
        Just("<style>"),
        Just("<textarea>"),
        Just("<title>"),
        Just("<img src='http://['>"),
        Just("<style>@import '';</style>"),
        Just("<link rel=stylesheet href='http://a:99999/x'>"),
    ];
    prop::collection::vec(piece, 0..14).prop_map(|parts| parts.concat())
}

#[test]
fn hardening_prop_comments_end_where_the_parser_ends_them() {
    runner(300)
        .run(&comment_soup(), |html| {
            match EngineDocument::from_html(&html, EngineOptions::default()) {
                Ok(mut doc) => {
                    doc.resolve(0.0).expect("resolve");
                    let _ = doc.take_resource_errors();
                }
                Err(EngineError::LimitExceeded {
                    limit: _,
                    observed: _,
                    max: _,
                }) => {}
                Err(other) => prop_assert!(false, "unexpected error {other}"),
            }
            Ok(())
        })
        .expect("no case panicked");
}

#[test]
fn hardening_prop_random_css_never_panics() {
    runner(64)
        .run(&soup(css_piece(), 40), |css| {
            let mut doc = EngineDocument::from_html(
                "<body><div id=a class=b><p>x</p></div></body>",
                options(&MapLoader::default(), tight()),
            )
            .expect("parses");
            match doc.add_stylesheet(&css) {
                Ok(_)
                | Err(EngineError::LimitExceeded {
                    limit: _,
                    observed: _,
                    max: _,
                }) => {}
                Err(other) => prop_assert!(false, "unexpected error {other}"),
            }
            doc.resolve(0.0).expect("resolve");
            Ok(())
        })
        .expect("no case panicked");
}

#[test]
fn hardening_prop_random_css_in_a_style_element_never_panics() {
    runner(64)
        .run(&soup(css_piece(), 40), |css| {
            let html =
                format!("<head><style>{css}</style></head><body><div id=a class=b>x</div></body>");
            match EngineDocument::from_html(&html, EngineOptions::default().with_limits(tight())) {
                Ok(mut doc) => {
                    let _ = doc.resolve(0.0);
                }
                Err(EngineError::LimitExceeded {
                    limit: _,
                    observed: _,
                    max: _,
                }) => {}
                Err(other) => prop_assert!(false, "unexpected error {other}"),
            }
            Ok(())
        })
        .expect("no case panicked");
}

#[test]
fn hardening_prop_the_scans_accept_any_text_without_panicking() {
    runner(2000)
        .run(
            &(soup(html_piece(), 60), soup(css_piece(), 60)),
            |(html, css)| {
                for limits in [Limits::default(), tight(), Limits::unlimited()] {
                    let _ = scan_html(&html, &limits, &base());
                    let _ = scan_css(&css, &limits, &base());
                }
                Ok(())
            },
        )
        .expect("no case panicked");
}

#[test]
fn hardening_prop_the_scans_accept_any_bytes_that_form_text() {
    runner(500)
        .run(&prop::collection::vec(any::<u8>(), 0..400), |bytes| {
            let text = String::from_utf8_lossy(&bytes);
            let _ = scan_html(&text, &tight(), &base());
            let _ = scan_css(&text, &tight(), &base());
            Ok(())
        })
        .expect("no case panicked");
}

/// A well-formed fragment: nested elements from a safe set, attributes, and text.
fn tree(depth: u32) -> BoxedStrategy<String> {
    let tag = prop_oneof![
        Just("div"),
        Just("span"),
        Just("b"),
        Just("section"),
        Just("ul"),
        Just("em"),
        Just("a"),
    ];
    let leaf = "[a-z ]{0,8}";
    leaf.prop_recursive(depth, 40, 4, move |inner| {
        (
            tag.clone(),
            prop::collection::vec("[a-z]{1,4}", 0..4),
            prop::collection::vec(inner, 0..4),
        )
            .prop_map(|(tag, attrs, kids)| {
                let attrs: Vec<String> = attrs
                    .iter()
                    .enumerate()
                    .map(|(i, a)| format!(" {a}{i}=x"))
                    .collect();
                let attrs = attrs.concat();
                format!("<{tag}{attrs}>{}</{tag}>", kids.concat())
            })
    })
    .boxed()
}

#[test]
fn hardening_prop_the_scan_never_rejects_a_well_formed_page_that_fits() {
    runner(48)
        .run(&tree(6), |body| {
            let html = format!("<!doctype html><html><head></head><body>{body}</body></html>");
            let parsed = EngineDocument::from_html(
                &html,
                EngineOptions::default().with_limits(Limits::unlimited()),
            )
            .expect("parses");
            let stats = tree_stats(&parsed.doc);
            // Limits set to exactly what the finished tree measures. The scan sees fewer
            // nodes and levels than the parser builds, so it must not be the one to refuse.
            let exact = Limits::default()
                .with_limit(LimitKind::NodeCount, stats.nodes)
                .with_limit(LimitKind::DomDepth, stats.depth)
                .with_limit(LimitKind::AttributeCount, stats.attributes);
            prop_assert!(scan_html(&html, &exact, &base()).is_ok());
            prop_assert!(
                EngineDocument::from_html(&html, EngineOptions::default().with_limits(exact))
                    .is_ok()
            );
            Ok(())
        })
        .expect("no case failed");
}
