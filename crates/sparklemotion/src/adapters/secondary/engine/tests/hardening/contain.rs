//! Documents that used to panic inside Blitz, Stylo, or Parley with the default limits, and the
//! containment that catches whatever the source-level fixes miss.
//!
//! Each document here crashed a probe with no loader, the default base URL and the default
//! limits. They must now load, resolve and lay out, with the cut-out part reported as a typed
//! error. A test that asserts `Ok` fails if only the panic containment is in place, because
//! containment turns the same document into `Err(EnginePanic)`.

use crate::adapters::secondary::engine::{
    EngineDocument, EngineError, EngineOptions, LimitKind, Limits, LoadError,
};
use crate::domain::geometry::{Point, Px};

/// Parses, resolves, snapshots and hit-tests, and returns what the resource log held.
fn survives(html: &str) -> Vec<LoadError> {
    let mut doc = EngineDocument::from_html(html, EngineOptions::default())
        .unwrap_or_else(|e| panic!("{html:?} did not load: {e}"));
    doc.resolve(0.0)
        .unwrap_or_else(|e| panic!("{html:?} did not resolve: {e}"));
    doc.layout_snapshot().expect("snapshot");
    doc.node_at_point(Point::new(Px(5.0), Px(5.0)))
        .expect("hit");
    assert!(!doc.is_poisoned());
    doc.take_resource_errors()
}

fn unresolvable(errors: &[LoadError]) -> usize {
    errors
        .iter()
        .filter(|e| matches!(e, LoadError::Unresolvable { url: _ }))
        .count()
}

#[test]
fn hardening_contain_urls_blitz_cannot_resolve_are_dropped_and_reported() {
    for html in [
        "<img src='http://['>",
        "<img src=http://[::1>",
        "<link rel=stylesheet href='http://a:99999/x'>",
        "<link rel=stylesheet href='https://exa mple.com/x'>",
        r"<link rel=stylesheet href='\\host\share\a.css'>",
        "<img src='http://[' srcset='http://[ 1x, http://[ 2x'>",
        "<img srcset='http://[ 1x' src='http://a:99999/'>",
        "<video poster='http://['></video>",
        "<form action='http://['><button formaction='http://['>b</button></form>",
        "<body background='http://['>x</body>",
        "<object data='http://['></object>",
        "<a href='http://['>x</a>",
        // Written with character references the scan decodes.
        "<img src='http&#58;//&#91;'>",
        "<img src='&#104;ttp://['>",
    ] {
        let errors = survives(html);
        assert!(unresolvable(&errors) >= 1, "{html:?}: {errors:?}");
    }
}

#[test]
fn hardening_contain_the_error_names_the_url_once() {
    let errors = survives("<img src='http://['><img src='http://['><img src='http://['>");
    assert_eq!(
        errors,
        [LoadError::Unresolvable {
            url: "http://[".to_owned()
        }]
    );
}

#[test]
fn hardening_contain_an_import_with_no_usable_target_is_cut_out() {
    for html in [
        "<style>@import '';</style><p>x",
        "<style>@import url( );</style><p>x",
        "<style>@import url();</style><p>x",
        "<style>@import \"\" screen;</style><p>x",
        "<style>@import url('http://[');</style><p>x",
        "<style>@import/**/'';</style><p>x",
        "<style>p{color:red}@import '';</style><p>x",
        // The CSS parser decodes the escapes before Blitz resolves the target.
        r"<style>@import 'h\74tp://[';</style><p>x",
    ] {
        let errors = survives(html);
        assert!(unresolvable(&errors) >= 1, "{html:?}: {errors:?}");
    }
}

#[test]
fn hardening_contain_a_good_import_next_to_a_bad_one_is_kept() {
    let errors = survives("<style>@import '';@import 'good.css';</style><p>x");
    assert_eq!(unresolvable(&errors), 1, "{errors:?}");
    // The good one reached the provider and failed there for want of a loader.
    assert!(
        errors
            .iter()
            .any(|e| matches!(e, LoadError::NoLoader { url: _ })),
        "{errors:?}"
    );
}

#[test]
fn hardening_contain_stylesheets_added_later_get_the_same_treatment() {
    let mut doc = EngineDocument::from_html("<p>x", EngineOptions::default()).expect("parses");
    doc.add_stylesheet("@import ''; p{color:red}")
        .expect("added with the import cut out");
    doc.resolve(0.0).expect("resolves");
    assert_eq!(unresolvable(&doc.take_resource_errors()), 1);
}

#[test]
fn hardening_contain_over_large_lengths_do_not_reach_parley() {
    for html in [
        r#"<div style="padding:1e38px;zoom:1e38">text</div>"#,
        "<div style='padding:1e38px'>text</div>",
        "<div style='font-size:1e38px'>text</div>",
        "<div style='line-height:1e38'>text</div>",
        "<div style='zoom:1e400'>text</div>",
        "<div style='width:1e38px;border-width:1e30px'>text text text</div>",
        "<style>div{padding:1e38px;margin:-1e38px}</style><div>text</div>",
    ] {
        survives(html);
    }
}

#[test]
fn hardening_contain_table_spans_that_overflowed_blitz_are_refused_and_ordinary_ones_are_not() {
    // Each cell keeps 1000 columns occupied in every later row, so the columns add up past
    // what Blitz's u16 counters hold (a slice panic in release, an add overflow in debug).
    let rows = "<tr><td rowspan=65534 colspan=1000>x</td></tr>".repeat(200);
    let html = format!("<table>{rows}</table>");
    let error = EngineDocument::from_html(&html, EngineOptions::default()).expect_err("refused");
    assert!(
        matches!(
            error,
            EngineError::LimitExceeded {
                limit: LimitKind::TableColumns,
                observed: _,
                max: _
            }
        ),
        "{error}"
    );
    survives("<table><tr><td rowspan=2>a</td><td>b</td></tr><tr><td>c</td></tr></table>");
    survives(&format!(
        "<table>{}</table>",
        "<tr><td rowspan=2 colspan=3>a</td></tr>".repeat(50)
    ));
}

#[test]
fn hardening_contain_self_closing_divs_are_refused_quickly() {
    // 90 000 of them is 540 KB and 90 000 nodes of depth. The scan used to count each one as
    // closed, so Blitz built the whole tree and the exact check refused it after 46 seconds.
    let html = "<div/>".repeat(90_000);
    let error = EngineDocument::from_html(&html, EngineOptions::default()).expect_err("too deep");
    // The assertion is on the typed error and the depth the scan stopped at. The scan stops
    // one level past the limit, so the refusal did not wait for a tree of 90 000 levels.
    let EngineError::LimitExceeded {
        limit: LimitKind::DomDepth,
        observed,
        max,
    } = error
    else {
        panic!("{error}");
    };
    assert_eq!(observed, max + 1);
}

#[test]
fn hardening_contain_a_panic_that_gets_past_the_scans_is_returned_as_an_error() {
    // `&colon;` is a character reference the scan does not decode, so it sees a relative
    // URL while Blitz sees `http://[` and panics. Containment is what is under test.
    let html = "<img src='http&colon;//['>";
    let error = EngineDocument::from_html(html, EngineOptions::default()).expect_err("panics");
    assert!(
        matches!(
            error,
            EngineError::EnginePanic {
                stage: "parse",
                message: _
            }
        ),
        "{error}"
    );
}

#[test]
fn hardening_contain_a_panic_poisons_the_document_and_later_calls_do_not_reach_it() {
    let mut doc = EngineDocument::from_html("<p id=a>x</p>", EngineOptions::default()).expect("ok");
    let a = doc.element_by_id("a").expect("a");
    let error = doc
        .guard_mut("test_stage", |_| {
            std::panic::panic_any("simulated engine panic");
        })
        .expect_err("panics");
    assert!(
        matches!(&error, EngineError::EnginePanic { stage: "test_stage", message } if message.contains("simulated")),
        "{error}"
    );
    assert!(doc.is_poisoned());

    let poisoned = |e: EngineError| {
        assert_eq!(
            e,
            EngineError::Poisoned {
                stage: "test_stage"
            }
        );
    };
    poisoned(doc.resolve(0.0).expect_err("resolve"));
    poisoned(doc.flush_styles(0.0).expect_err("flush"));
    poisoned(doc.set_media(doc.media()).expect_err("media"));
    poisoned(
        doc.set_attribute(a, "class", "x")
            .expect_err("set_attribute"),
    );
    poisoned(doc.set_text(a, "y").expect_err("set_text"));
    poisoned(doc.append_element(a, "b").expect_err("append"));
    poisoned(doc.add_stylesheet("p{}").expect_err("add_stylesheet"));
    poisoned(doc.rect_of(a).expect_err("rect_of"));
    poisoned(doc.layout_snapshot().expect_err("layout_snapshot"));
    poisoned(
        doc.node_at_point(Point::new(Px(1.0), Px(1.0)))
            .expect_err("hit test"),
    );
    poisoned(doc.query_selector("p").expect_err("query"));
    poisoned(doc.computed_style(a, "width").expect_err("computed_style"));
    // The lookups that cannot fail answer as if the document were empty.
    assert_eq!(doc.element_by_id("a"), None);
    assert_eq!(doc.root(), None);
    assert!(!doc.supports("(display:grid)"));
}

#[test]
fn hardening_contain_a_panic_in_one_document_does_not_touch_the_next() {
    let html = "<img src='http&colon;//['>";
    assert!(EngineDocument::from_html(html, EngineOptions::default()).is_err());
    let mut doc = EngineDocument::from_html("<p>fine</p>", EngineOptions::default()).expect("ok");
    doc.resolve(0.0).expect("resolves");
}

#[test]
fn hardening_contain_the_mutation_api_refuses_urls_blitz_cannot_resolve() {
    let mut doc = EngineDocument::from_html("<img id=i><a id=a>x</a>", EngineOptions::default())
        .expect("parses");
    let img = doc.element_by_id("i").expect("img");
    let error = doc
        .set_attribute(img, "src", "http://[")
        .expect_err("refused");
    assert!(
        matches!(
            error,
            EngineError::UnresolvableUrl {
                attribute: _,
                url: _
            }
        ),
        "{error}"
    );
    let error = doc
        .set_attribute(img, "SRC", "http://a:99999/")
        .expect_err("refused");
    assert!(
        matches!(
            error,
            EngineError::UnresolvableUrl {
                attribute: _,
                url: _
            }
        ),
        "{error}"
    );
    // A fine value still goes through, and the document keeps working.
    doc.set_attribute(img, "src", "a.png").expect("ok");
    doc.resolve(0.0).expect("resolves");
    assert!(!doc.is_poisoned());
}

#[test]
fn hardening_contain_a_base_url_that_cannot_be_a_base_is_refused() {
    for base in [
        "data:text/html,hi",
        "javascript:alert(1)",
        "about:blank",
        "mailto:a@b",
    ] {
        let error = EngineDocument::from_html(
            "<img src=x.png>",
            EngineOptions::default().with_base_url(base),
        )
        .expect_err(base);
        assert!(
            matches!(error, EngineError::InvalidBaseUrl { url: _ }),
            "{base}: {error}"
        );
    }
}

#[test]
fn hardening_contain_unlimited_limits_still_contain_panics() {
    let options = EngineOptions::default().with_limits(Limits::unlimited());
    let mut doc = EngineDocument::from_html("<img src='http://['>", options).expect("loads");
    doc.resolve(0.0).expect("resolves");
}

#[test]
fn hardening_contain_loaded_and_imported_stylesheets_are_cleaned_too() {
    use super::support::{MapLoader, options};
    // A linked sheet, a sheet it imports, and a sheet an inline style imports each hold
    // something Blitz panics on. Their bytes come from the loader, not from the document.
    let loader = MapLoader::new([
        (
            "/a.css",
            b"@import ''; @import 'b.css'; p{padding:1e38px;zoom:1e38;color:red}".to_vec(),
        ),
        ("/b.css", b"@import url( ); p{margin:1e38px}".to_vec()),
        (
            "/c.css",
            b"@import url('http://['); a{width:1e400px}".to_vec(),
        ),
    ]);
    let mut doc = EngineDocument::from_html(
        "<link rel=stylesheet href=a.css><style>@import 'c.css';</style><p>text text</p>",
        options(&loader, Limits::default()),
    )
    .expect("loads");
    doc.resolve(0.0).expect("resolves");
    assert!(!doc.is_poisoned());
    let errors = doc.take_resource_errors();
    // The empty target of a.css and of b.css is one error: a repeat is kept once.
    assert_eq!(unresolvable(&errors), 2, "{errors:?}");
}

#[test]
fn hardening_contain_markup_inside_a_foreign_style_element_is_still_scanned() {
    // Inside `svg` the HTML parser does not treat `<style>` as raw text, so the `<link>` is a
    // real element. The proptests found this document: the scan had skipped it as CSS text.
    let errors = survives("<svg><g><style><link rel=stylesheet href='http://['></style></g></svg>");
    assert_eq!(unresolvable(&errors), 1, "{errors:?}");
    // The CSS in it is still measured.
    let errors = survives("<svg><style>@import '';</style></svg>");
    assert_eq!(unresolvable(&errors), 1, "{errors:?}");
}

#[test]
fn hardening_contain_a_bogus_comment_hides_the_tags_inside_it_from_the_scan_too() {
    // `</<img ...>` is a comment to the HTML parser. Reading `<img` as a tag took the scan out
    // of step with the parser, which then saw the iframe's neighbour as a real element.
    let html = "<svg><g></<img src='http://['><iframe srcdoc='&lt;b&gt;x'><img src='http://['>";
    let errors = survives(html);
    assert!(unresolvable(&errors) >= 1, "{errors:?}");
}

#[test]
fn hardening_contain_an_abrupt_empty_comment_does_not_hide_markup_from_the_scan() {
    // `<!-->` and `<!--->` are whole comments: they end at the `>`. The scan once took them
    // for the start of a comment that runs to `-->`, so it skipped the markup after them
    // that the parser reads, and Blitz panicked on what the scan should have cut out.
    for html in [
        "<!--><img src='http://['>",
        "<!---><img src='http://['>",
        "<!--><img src=http://[::1>",
        r"<!--><link rel=stylesheet href='\\host\share\a.css'>",
        "<!--><link rel=stylesheet href='http://a:99999/x'>",
        "<!---><link rel=stylesheet href='http://a:99999/x'>",
        "<!--><style>@import '';</style><p>x",
        "<!---><style>@import '';</style><p>x",
        "<!--><style>@import url('http://[');</style><p>x",
        "<p>a</p><!--><img src='http://['>",
    ] {
        let errors = survives(html);
        assert!(unresolvable(&errors) >= 1, "{html:?}: {errors:?}");
    }
}

#[test]
fn hardening_contain_a_comment_with_no_end_runs_to_the_end_of_the_input() {
    // The parser does the same, so the markup inside is never built and needs no cutting.
    for html in [
        "<!--<img src='http://['>",
        "<!-- <img src='http://['> -- >",
        "<!--x<style>@import '';</style>",
        "<!-- a -- b -- c",
    ] {
        let errors = survives(html);
        assert_eq!(unresolvable(&errors), 0, "{html:?}: {errors:?}");
    }
}

#[test]
fn hardening_contain_a_comment_closed_by_bang_is_a_comment_and_ends_there() {
    // `--!>` closes a comment in the HTML5 tokenizer (a parse error, but a close).
    for html in [
        "<!-- a --!><img src='http://['>",
        "<!-- a -- b --><img src='http://['>",
        "<!----><img src='http://['>",
        "<!----!><img src='http://['>",
        // A `<!--` inside a comment starts the tokenizer's closing run, so `<!-->` ends it.
        "<!-- a <!--><img src='http://['>",
        "<!-- a <!---><img src='http://['>",
    ] {
        let errors = survives(html);
        assert!(unresolvable(&errors) >= 1, "{html:?}: {errors:?}");
    }
}

#[test]
fn hardening_contain_an_end_tag_that_matches_nothing_does_not_leave_foreign_content() {
    // `</math>` inside `<svg>` closes nothing, so the `title` is still an svg element, whose
    // content the parser reads as markup. The scan used to take the end tag as leaving foreign
    // content, read `<title>` as raw text, and miss the image the parser then built.
    for html in [
        "<svg></math><title><img src='http://['></title>",
        "<math></svg><title><img src='http://['></title>",
        "<svg><style></math><title><td rowspan=65534 colspan=1000><!-- <!--><img src='http://['>",
    ] {
        let errors = survives(html);
        assert!(unresolvable(&errors) >= 1, "{html:?}: {errors:?}");
    }
}

#[test]
fn hardening_contain_a_title_after_the_svg_closed_is_text_again() {
    // The same end tags with the `svg` really closed: `<title>` is RCDATA, the image inside
    // it is text, and nothing is cut.
    let errors = survives("<svg><g></svg></math><title><img src='http://['></title>");
    assert_eq!(unresolvable(&errors), 0, "{errors:?}");
}

#[test]
fn hardening_contain_a_script_that_escapes_ends_where_the_parser_ends_it() {
    // After `<!--` a `<script` opens a second level where `</script>` closes only that level,
    // so the markup after the second `</script>` is real. The scan used to end the script at
    // the first one and read the rest as a comment.
    for html in [
        r"</style><script><!--<script></script><!--</script><link rel=stylesheet href='\\host\share\a.css'>",
        "<script><!--<script></script></script><img src='http://['>",
        "<script><!-- <script ></script ></script><img src='http://['>",
        "<script><!--<script/></script></script><img src='http://['>",
        // `-->` leaves the escape, so the first `</script>` ends the script.
        "<script><!--<script>--></script><img src='http://['>",
        "<script><!--></script><img src='http://['>",
    ] {
        let errors = survives(html);
        assert!(unresolvable(&errors) >= 1, "{html:?}: {errors:?}");
    }
    // `</scripts>` is not an end tag, so the image is still script text.
    let errors = survives("<script></scripts><img src='http://['></script>");
    assert_eq!(unresolvable(&errors), 0, "{errors:?}");
}

#[test]
fn hardening_contain_cdata_is_a_section_only_when_the_current_node_is_foreign() {
    // In `svg` the section runs to `]]>`, so the `<!--` inside it starts nothing and the link
    // after it is real.
    for html in [
        r"<svg><g><![CDATA[<div><!--]]><link rel=stylesheet href='\\host\share\a.css'>",
        "<svg><title><![CDATA[<!--]]><img src='http://['>",
        "<math><mi><![CDATA[<!--]]><img src='http://['>",
        "<svg><g><![CDATA[x]]><img src='http://['>",
    ] {
        let errors = survives(html);
        assert!(unresolvable(&errors) >= 1, "{html:?}: {errors:?}");
    }
    // In HTML, and under an HTML element inside an integration point, it is a bogus comment
    // that ends at the first `>`, and what it holds is not markup.
    for html in [
        "<![CDATA[<img src='http://['>]]>",
        "<svg><foreignObject><div><![CDATA[<img src='http://['>]]>",
    ] {
        let errors = survives(html);
        assert_eq!(unresolvable(&errors), 0, "{html:?}: {errors:?}");
    }
}

#[test]
fn hardening_contain_a_foreign_style_that_holds_markup_is_not_a_stylesheet() {
    // An `svg` `<style>` takes the text of all its children as CSS, so the `@import` after the
    // comment is read by Stylo although the scan sees only the text before the first
    // `</style`. The element is renamed and what it holds is no longer CSS.
    for html in [
        "<svg><style><style>@import '';</style><?<style>@import '';</style>",
        "<svg><style>a{}<!-- c -->@import '';</style>",
        "<svg><style><b></b>@import '';</style>",
    ] {
        survives(html);
    }
}

#[test]
fn hardening_contain_a_foreign_style_wrapped_in_cdata_is_left_alone() {
    use super::support::base;
    use crate::adapters::secondary::engine::html_scan::scan_html;
    let html = "<svg><style><![CDATA[ .a{color:red} ]]></style></svg>";
    let report = scan_html(html, &Limits::default(), &base()).expect("scans");
    assert_eq!(report.edits.len(), 0);
    let html = "<svg><style>a{<!-- c -->}</style></svg>";
    let report = scan_html(html, &Limits::default(), &base()).expect("scans");
    assert_eq!(report.edits.len(), 1);
}

#[test]
fn hardening_contain_an_equals_sign_that_starts_an_attribute_name_is_part_of_the_name() {
    // The tag ends at the first `>`, so the link after it is a real tag.
    for html in [
        r#"<a="<img src=a.png alt=x><link rel=stylesheet href='\\host\share\a.css'>"#,
        "<a ='x'><img src='http://['>",
        "<a ==x><img src='http://['>",
        "<p =<img src='http://['>",
    ] {
        let errors = survives(html);
        assert!(unresolvable(&errors) >= 1, "{html:?}: {errors:?}");
    }
}

#[test]
fn hardening_contain_an_element_in_foreign_content_has_the_namespace_of_its_parent() {
    // `<svg>` inside `<math>` is a MathML element, so the `title` after it is not an HTML
    // integration point, `script` is not raw text, and `img` breaks out of foreign content.
    let html = "<math><svg><title><script><img src='http://['>";
    let errors = survives(html);
    assert!(unresolvable(&errors) >= 1, "{html:?}: {errors:?}");
}

#[test]
fn hardening_contain_a_math_element_inside_svg_is_an_svg_element() {
    // `title` is then an svg integration point, `script` is raw text there, and the image
    // inside it is text.
    // So is an `svg` inside a MathML text integration point, which is read as HTML and so
    // starts a real `svg`.
    for html in [
        "<svg><math><title><script><img src='http://['>",
        "<math><mi><svg><desc><script><img src='http://['>",
    ] {
        let errors = survives(html);
        assert_eq!(unresolvable(&errors), 0, "{html:?}: {errors:?}");
    }
}

#[test]
fn hardening_contain_an_end_tag_inside_an_integration_point_closes_only_html_elements() {
    // `</div>` closes nothing, so `<noscript>` is still the current node, an HTML element, and
    // `<![CDATA[` is a bogus comment that ends at the first `>`.
    let errors = survives(
        "<svg><title><noscript></div><![CDATA[<div><link rel=stylesheet href='http://a:99999/x'>",
    );
    assert!(unresolvable(&errors) >= 1, "{errors:?}");
}
