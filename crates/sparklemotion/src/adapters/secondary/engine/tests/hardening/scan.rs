//! The pre-parse scans on their own, without a document.

use super::support::base;
use crate::adapters::secondary::engine::css_scan::scan_css;
use crate::adapters::secondary::engine::dom_check::tree_stats;
use crate::adapters::secondary::engine::html_scan::scan_html;
use crate::adapters::secondary::engine::limits::{Exceeded, LimitKind, Limits};
use crate::adapters::secondary::engine::{EngineDocument, EngineOptions};

fn html_trip(html: &str, limits: Limits) -> Option<LimitKind> {
    scan_html(html, &limits, &base()).err().map(|e| e.limit)
}

fn css_trip(css: &str, limits: Limits) -> Option<LimitKind> {
    scan_css(css, &limits, &base()).err().map(|e| e.limit)
}

#[test]
fn hardening_scan_depth_is_exact_at_the_limit() {
    // html and body supply depth 2, so n divs put the deepest at n + 2.
    let limits = Limits::default().with_limit(LimitKind::DomDepth, 12);
    let nested = |n: usize| format!("{}{}", "<div>".repeat(n), "</div>".repeat(n));
    assert_eq!(html_trip(&nested(10), limits), None);
    assert_eq!(html_trip(&nested(11), limits), Some(LimitKind::DomDepth));
}

#[test]
fn hardening_scan_stops_at_the_first_crossing() {
    let limits = Limits::default().with_limit(LimitKind::DomDepth, 5);
    let err = scan_html(&"<div>".repeat(1_000_000), &limits, &base()).expect_err("too deep");
    assert_eq!(
        err,
        Exceeded {
            limit: LimitKind::DomDepth,
            observed: 6,
            max: 5
        },
        "it stops one past the limit instead of measuring a million levels"
    );
}

#[test]
fn hardening_scan_does_not_deepen_for_implied_end_tags_or_void_elements() {
    let limits = Limits::default().with_limit(LimitKind::DomDepth, 4);
    // Unclosed p, li and td are closed by the parser, so none of these nests.
    let flat = format!(
        "{}{}{}",
        "<p>x".repeat(500),
        "<ul>".to_owned() + &"<li>x".repeat(500),
        "<br><img src=a>".repeat(500),
    );
    assert_eq!(html_trip(&flat, limits), None);
}

#[test]
fn hardening_scan_counts_a_self_closing_div_as_open() {
    // A trailing slash closes nothing in HTML outside SVG and MathML, so `<div/>` nests
    // exactly like `<div>` and the parser builds a tree just as deep. Counting it as closed
    // let a document of 90 000 of them past the pre-scan.
    let limits = Limits::default().with_limit(LimitKind::DomDepth, 12);
    // html and body supply depth 2, so eleven divs put the deepest at 13.
    assert_eq!(html_trip(&"<div/>".repeat(10), limits), None);
    assert_eq!(
        html_trip(&"<div/>".repeat(11), limits),
        Some(LimitKind::DomDepth)
    );

    // Inside SVG the slash does close the element, so those do not nest.
    let svg = "<svg><g/></svg>".repeat(10);
    assert_eq!(html_trip(&svg, limits), None);
}

#[test]
fn hardening_scan_counts_nodes_attributes_and_ignores_script_and_comment_text() {
    let limits = Limits::default().with_limit(LimitKind::NodeCount, 3);
    assert_eq!(html_trip("<b></b><i></i><u></u>", limits), None);
    assert_eq!(
        html_trip("<b></b><i></i><u></u><s></s>", limits),
        Some(LimitKind::NodeCount)
    );
    // Tag-looking text inside script, comments and attribute values is not markup.
    let hidden =
        "<script>if (a<b) { '<i><i><i><i>' }</script><!-- <b><b><b><b> --><p title='<b><b><b>'>";
    assert_eq!(html_trip(hidden, limits), None);

    let attrs = Limits::default().with_limit(LimitKind::AttributeCount, 4);
    assert_eq!(html_trip("<p a b c='x y' d=1>", attrs), None);
    assert_eq!(
        html_trip("<p a b c='x y' d=1 e>", attrs),
        Some(LimitKind::AttributeCount)
    );
}

#[test]
fn hardening_scan_counts_no_node_the_parser_does_not_make() {
    // The parser drops a doctype, and it merges a text run into the text node before it when
    // nothing but an end tag it ignores separates them. A scan that counts either of them
    // refuses a document the parser accepts.
    let four = Limits::default().with_limit(LimitKind::NodeCount, 4);
    // The html, the body, a div and its text: four nodes. The doctype is not one of them,
    // because the parser does not make a node for it.
    let doctype = "<!doctype html><html><body><div>x</div></body></html>";
    assert_eq!(html_trip(doctype, four), None);
    let three = Limits::default().with_limit(LimitKind::NodeCount, 3);
    assert_eq!(html_trip(doctype, three), Some(LimitKind::NodeCount));
    // The div and one text node: the runs after the end tags the parser ignores are merged
    // into the text node before them, so the three of them are one node.
    assert_eq!(html_trip("<div>a</span>b</span>c</div>", four), None);
}

#[test]
fn hardening_the_scan_accepts_a_document_the_parser_merges_text_in() {
    // The parser closes an open anchor when another one starts, and merges the text around
    // them into one text node, so the tree it builds is smaller than the tag stream. The
    // scan must not count a node the parser does not make, or it refuses the document.
    let html = "<!doctype html><html><head></head><body><div><a><a></a>a</a>a</div></body></html>";
    let parsed = EngineDocument::from_html(
        html,
        EngineOptions::default().with_limits(Limits::unlimited()),
    )
    .expect("parses");
    let stats = tree_stats(&parsed.doc);
    // The limits are exactly what the finished tree measures, so the scan has to accept the
    // document the parser accepts.
    let exact = Limits::default()
        .with_limit(LimitKind::NodeCount, stats.nodes)
        .with_limit(LimitKind::DomDepth, stats.depth)
        .with_limit(LimitKind::AttributeCount, stats.attributes);
    assert!(
        scan_html(html, &exact, &base()).is_ok(),
        "the scan accepts a document the parser accepts"
    );
}

#[test]
fn hardening_scan_reads_iframe_srcdoc_as_a_nested_document() {
    let limits = Limits::default().with_limit(LimitKind::NodeCount, 6);
    let inner = "&lt;b&gt;&lt;/b&gt;".repeat(6);
    let html = format!("<iframe srcdoc=\"{inner}\"></iframe>");
    assert_eq!(html_trip(&html, limits), Some(LimitKind::NodeCount));
    let hex = "&#x3c;i&#62;".repeat(6);
    let html = format!("<iframe srcdoc='{hex}'></iframe>");
    assert_eq!(html_trip(&html, limits), Some(LimitKind::NodeCount));
    // A srcdoc that nests itself ten deep gets no further than the engine would.
    let mut nested = String::from("<b>");
    for _ in 0..12 {
        nested = format!(
            "<iframe srcdoc=\"{}\"></iframe>",
            nested.replace('<', "&lt;").replace('&', "&amp;")
        );
    }
    assert_eq!(html_trip(&nested, Limits::default()), None);
}

#[test]
fn hardening_scan_measures_style_elements_as_css() {
    let limits = Limits::default().with_limit(LimitKind::CssRules, 2);
    assert_eq!(html_trip("<style>a{}b{}</style>", limits), None);
    assert_eq!(
        html_trip("<style>a{}b{}c{}</style>", limits),
        Some(LimitKind::CssRules)
    );
}

#[test]
fn hardening_scan_survives_cut_off_markup() {
    for html in [
        "<",
        "<a",
        "<a b",
        "<a b=",
        "<a b='",
        "<!--",
        "<!",
        "</",
        "</a",
        "<style>a{",
        "<iframe srcdoc=",
    ] {
        assert_eq!(html_trip(html, Limits::default()), None, "{html:?}");
    }
}

#[test]
fn hardening_the_scan_sees_the_markup_the_parser_builds_in_foreign_content() {
    // A raw-text element in foreign content holds markup and not text: the parser reads the
    // `img` as an element, and Blitz resolves the URL in it. A scan that read the content
    // as text would let the URL through, and the engine would panic on it.
    let html = "<div><math></div <foreignObject><svg><g></math><xmp><img src='http://['>";
    let report = scan_html(html, &Limits::default(), &base()).expect("scans");
    assert_eq!(
        report.refused.len(),
        1,
        "the scan refuses the URL the parser builds: {:?}",
        report.refused
    );
    assert_eq!(report.edits.len(), 1, "{:?}", report.edits);
}

#[test]
fn hardening_the_scan_does_not_skip_what_the_parser_holds_as_text() {
    // Every one of these holds its content as text, so the parser builds no element in it
    // and there is no URL to refuse.
    for html in [
        "<xmp><img src='http://['>",
        "<p><xmp><img src='http://['>",
        "<table><textarea><img src='http://['>",
        "<table><script><img src='http://['>",
        "<select><style></select><img src='http://['>",
        "<math><mi><script><img src='http://['>",
        "<svg><desc><script><img src='http://['>",
    ] {
        let report = scan_html(html, &Limits::default(), &base()).expect("scans");
        assert!(report.refused.is_empty(), "{html}: {:?}", report.refused);
        assert!(report.edits.is_empty(), "{html}: {:?}", report.edits);
    }
}

fn selector(parts: usize) -> String {
    format!("{}{{}}", vec!["a"; parts].join(" "))
}

#[test]
fn hardening_css_selector_complexity_is_exact_at_the_limit() {
    // `a b c` is five tokens: three names and two descendant combinators.
    let limits = Limits::default().with_limit(LimitKind::SelectorComplexity, 9);
    assert_eq!(css_trip(&selector(5), limits), None);
    assert_eq!(
        css_trip(&selector(6), limits),
        Some(LimitKind::SelectorComplexity)
    );
    assert_eq!(css_trip("a > b + c ~ d e {}", limits), None);
}

#[test]
fn hardening_css_a_selector_list_is_measured_per_selector() {
    let limits = Limits::default().with_limit(LimitKind::SelectorComplexity, 5);
    assert_eq!(
        css_trip(&format!("{}{{}}", vec!["a b c"; 1000].join(",")), limits),
        None
    );
    // Inside :is() the list is part of one selector.
    let bomb = format!("a:is({}){{}}", vec!["a"; 100].join(","));
    assert_eq!(css_trip(&bomb, limits), Some(LimitKind::SelectorComplexity));
}

#[test]
fn hardening_css_declarations_and_at_rule_preludes_are_not_selectors() {
    let limits = Limits::default().with_limit(LimitKind::SelectorComplexity, 5);
    let long_value = format!("a{{margin: {} }}", "1px ".repeat(100));
    assert_eq!(css_trip(&long_value, limits), None);
    let at = format!(
        "@media {} {{ a{{}} }}",
        "(min-width: 1px) and ".repeat(50) + "screen"
    );
    assert_eq!(css_trip(&at, limits), None);
}

#[test]
fn hardening_css_nesting_and_rule_count_are_exact_at_the_limit() {
    let nesting = Limits::default().with_limit(LimitKind::CssNestingDepth, 3);
    assert_eq!(css_trip("a{b{c{}}}", nesting), None);
    assert_eq!(
        css_trip("a{b{c{d{}}}}", nesting),
        Some(LimitKind::CssNestingDepth)
    );
    let rules = Limits::default().with_limit(LimitKind::CssRules, 3);
    assert_eq!(css_trip("a{}b{}c{}", rules), None);
    assert_eq!(css_trip("a{}b{}c{}d{}", rules), Some(LimitKind::CssRules));
}

#[test]
fn hardening_css_braces_in_strings_comments_and_urls_are_not_syntax() {
    let limits = Limits::default().with_limit(LimitKind::CssRules, 1);
    let css = "a{content:'}}}{{{'; background:url(x{y};z) } /* b{}c{}d{} */ @import 'q{';";
    assert_eq!(css_trip(css, limits), None);
    // An escaped quote does not end the string early.
    assert_eq!(css_trip(r#"a{content:"\"{{{{"}"#, limits), None);
}

#[test]
fn hardening_css_reports_import_targets_in_both_forms() {
    let css = "@import 'a.css'; @IMPORT url(b.css); @import url( \"c.css\" ) screen; a{}";
    let report = scan_css(css, &Limits::default(), &base()).expect("scans");
    assert_eq!(report.imports, ["a.css", "b.css", "c.css"]);
}

#[test]
fn hardening_css_sheet_size_is_exact_at_the_limit() {
    let limits = Limits::default().with_limit(LimitKind::StylesheetBytes, 8);
    assert_eq!(css_trip("a{}     ", limits), None);
    assert_eq!(
        css_trip("a{}      ", limits),
        Some(LimitKind::StylesheetBytes)
    );
}

#[test]
fn hardening_css_survives_cut_off_input() {
    for css in [
        "a{",
        "a{b:'",
        "/*",
        "@import",
        "@import url(",
        "@import '",
        "url(",
        "a[",
        "\\",
        "a{b:url(x",
    ] {
        assert_eq!(css_trip(css, Limits::default()), None, "{css:?}");
    }
}

#[test]
fn hardening_scan_comments_end_where_the_html5_tokenizer_ends_them() {
    use crate::adapters::secondary::engine::html_scan::comment_end;
    // Each case is the text after `<!--`, and where the comment ends (the end of the text for
    // a comment that does not end).
    for (after_open, end) in [
        (">x", 1),
        ("->x", 2),
        ("-->x", 3),
        ("a-->x", 4),
        ("a--!>x", 5),
        ("a--->x", 5),
        ("a -- b -->x", 10),
        ("a --> b", 5),
        ("a <!-->x", 7),
        ("a <!--->x", 8),
        ("a <!-- b -->x", 12),
        ("a <!-x-->x", 9),
        ("a-- >x-->y", 9),
        ("--!>x", 4),
        ("-!>x", 4),
        ("a", 1),
        ("a--", 3),
        ("a--!", 4),
        ("", 0),
        ("-", 1),
        ("--", 2),
    ] {
        let at = comment_end(after_open.as_bytes(), 0);
        assert_eq!(at, end, "<!--{after_open}");
    }
}

#[test]
fn hardening_scan_script_content_ends_where_the_html5_tokenizer_ends_it() {
    use crate::adapters::secondary::engine::html_scan::script_end;
    // Each case is the text after `<script>`, and the index of the `</script` that ends it.
    for (text, end) in [
        ("x</script>", 1),
        ("</script >", 0),
        ("</scripts></script>", 10),
        ("<!--</script>", 4),
        ("<!--<script></script></script>", 21),
        ("<!--<script>--></script>", 15),
        ("<!--></script>", 5),
        ("<!-- <script/></script></script>", 23),
        ("<!--<script></script><!--</script>", 25),
        ("no end", 6),
    ] {
        assert_eq!(script_end(text.as_bytes(), 0), end, "{text}");
    }
}
