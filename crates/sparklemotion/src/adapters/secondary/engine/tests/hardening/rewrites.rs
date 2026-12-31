//! What the rewriting passes change, and what they must not. The scans clamp numbers, cut URLs
//! and `@import` rules, and clamp HTML length attributes. Every one of those edits must leave
//! the rest of a valid document byte for byte as written.

use std::path::{Path, PathBuf};

use super::support::{base, tripped};
use crate::adapters::secondary::engine::html_scan::scan_html;
use crate::adapters::secondary::engine::{
    EngineDocument, EngineError, EngineOptions, LimitKind, Limits, silence_contained_panics,
};

fn load(html: &str) -> EngineDocument {
    EngineDocument::from_html(html, EngineOptions::default()).expect("parses")
}

/// The text of every `<style>` element, in document order.
fn style_texts(doc: &EngineDocument) -> Vec<String> {
    doc.query_selector_all("style")
        .expect("query")
        .into_iter()
        .map(|style| doc.text_content(style).expect("text"))
        .collect()
}

/// A page with every kind of text that a byte scan once read as a number.
const VALID_STYLE: &str = "
    :root{--accent:#9e9e9e;--ink:#3e2723;--big:#99999999}
    body{color:#e2e8f0;background:#1e293b;border-color:#8e8e93}
    .col-99999999{width:10px}
    @keyframes k1e99{from{opacity:0}to{opacity:1}}
    @font-face{font-family:Foo99999999999;src:local(x);unicode-range:U+2E80-2EFF,U+1E9E}
    h1{font-family:Foo99999999999;color:#7e57c2;z-index:2147483647;order:2147483647}
    p::after{content:'99999999999 1e99';background:url(a99999999999.png)}
    /* 99999999999px 1e99 */
    a{margin-left:-9999px;color:#1e8449;border-color:#8e44ad #99999999}
";

#[test]
fn hardening_rewrite_a_valid_stylesheet_keeps_every_byte() {
    let html = format!("<style>{VALID_STYLE}</style><body><h1>t</h1><p>x</p>");
    let doc = load(&html);
    assert_eq!(style_texts(&doc), [VALID_STYLE]);
}

#[test]
fn hardening_rewrite_a_valid_style_attribute_keeps_every_byte() {
    for value in [
        "color:#9e9e9e",
        "color:#e2e8f0;background:#1e293b",
        "font-family:Foo99999999999;color:#3e2723",
        "margin-left:-9999px;z-index:2147483647",
        "content:'99999999999';color:#8e8e93",
    ] {
        let html = format!("<p id=a style=\"{value}\">x</p>");
        let doc = load(&html);
        let a = doc.element_by_id("a").expect("a");
        assert_eq!(
            doc.attribute(a, "style").expect("attr").as_deref(),
            Some(value)
        );
    }
}

#[test]
fn hardening_rewrite_a_hex_colour_still_computes_to_its_colour() {
    let mut doc = load(
        "<style>#b{color:#e2e8f0}#c{color:#3e2723}</style><p id=a style='color:#9e9e9e'>x</p><p id=b>y</p><p id=c>z</p>",
    );
    doc.resolve(0.0).expect("resolves");
    for (id, expected) in [
        ("a", "rgb(158, 158, 158)"),
        ("b", "rgb(226, 232, 240)"),
        ("c", "rgb(62, 39, 35)"),
    ] {
        let node = doc.element_by_id(id).expect("element");
        assert_eq!(
            doc.computed_style(node, "color").expect("color"),
            expected,
            "#{id}"
        );
    }
}

#[test]
fn hardening_rewrite_a_negative_length_stays_negative() {
    let doc = load("<p id=a style='margin-left:-99999999px;margin-top:-1e30px'>x</p>");
    let a = doc.element_by_id("a").expect("a");
    assert_eq!(
        doc.attribute(a, "style").expect("attr").as_deref(),
        Some("margin-left:-2097152px;margin-top:-2097152px")
    );
    let mut doc = load("<p id=a>x</p>");
    let a = doc.element_by_id("a").expect("a");
    doc.set_attribute(a, "style", "margin-left:-99999999px;z-index:2147483647")
        .expect("sets");
    assert_eq!(
        doc.attribute(a, "style").expect("attr").as_deref(),
        Some("margin-left:-2097152px;z-index:2147483647")
    );
}

#[test]
fn hardening_rewrite_a_style_element_changed_through_the_api_is_clamped_in_place() {
    let mut doc = load("<style>a{}</style><p>x</p>");
    let style = doc.query_selector("style").expect("query").expect("style");
    doc.set_text(
        style,
        "a{color:#9e9e9e;margin:-99999999px;unicode-range:U+1E9E}",
    )
    .expect("sets");
    assert_eq!(
        style_texts(&doc),
        ["a{color:#9e9e9e;margin:-2097152px;unicode-range:U+1E9E}"]
    );
}

#[test]
fn hardening_rewrite_a_character_reference_cannot_hide_a_big_number() {
    silence_contained_panics();
    for html in [
        "<table width=\"&#52;0000000\"><tr><td>a b c d</td></tr></table>",
        "<table width=&#x34;0000000><tr><td>a b c d</td></tr></table>",
        "<table width='&#52&#48&#48&#48&#48&#48&#48&#48'><tr><td>a b c d</td></tr></table>",
        "<table><tr><td width='&Tab;&NewLine;99999999999'>a b c d</td></tr></table>",
        "<p style='padding:&#49;e38px'>a b c d</p>",
        "<p style='padding:&#x31;e38px;margin:&amp;'>a b c d</p>",
    ] {
        let mut doc = load(html);
        doc.resolve(0.0).unwrap_or_else(|e| panic!("{html}: {e}"));
        assert!(!doc.is_poisoned(), "{html}");
    }
}

/// The documents the second evaluation used against the HTML length attributes.
#[test]
fn hardening_rewrite_html_length_attributes_do_not_reach_parley() {
    silence_contained_panics();
    for html in [
        "<table width=1e38><tr><td>a b c d</td></tr></table>",
        "<table width=99999999999><tr><td>a b c d</td></tr></table>",
        "<table height=99999999999><tr><td>a b c d</td></tr></table>",
        "<table cellpadding=99999999999><tr><td>a b</td></tr></table>",
        "<table cellspacing=99999999999><tr><td>a b</td></tr></table>",
        "<table border=99999999999><tr><td>a b</td></tr></table>",
        "<table><tr><td width=99999999999>a b c d</td></tr></table>",
        "<table><tr><td height=99999999999>a b c d</td></tr></table>",
        "<p width=99999999999 height=99999999999>a b</p>",
        "<table width=1e38>x</table>",
        "<table width=2147483648><tr><td>a b c d</td></tr></table>",
        "<table width=100000000><tr><td>a b c d</td></tr></table>",
        "<table width=40000000><tr><td>a b c d</td></tr></table>",
        "<table width=99999999%><tr><td>a b c d</td></tr></table>",
        "<img width=40000000 height=40000000 hspace=99999999 vspace=99999999 border=4000000000>a b",
        "<hr width=40000000>a b c d",
        "<table><colgroup><col width=99999999999></colgroup><tr><td>a b</td></tr></table>",
        "<textarea rows=1e38 cols=1e38>a b c</textarea>",
        "<textarea rows=inf cols=nan>a b c</textarea>",
        "<canvas width=1e38 height=1e38></canvas>a b",
        "<body marginwidth=99999999999 leftmargin=99999999999 topmargin=99999999999>a b c d",
        "<svg width=1e30px height=99999999em><rect/></svg>a b",
        "<iframe width=99999999999 height=99999999999></iframe>a b",
        "<video width=99999999999></video>a b",
        "<td WIDTH=99999999999>a b c d",
        "<table width = '99999999999'><tr><td>a b c d</td></tr></table>",
    ] {
        let mut doc = load(html);
        doc.resolve(0.0).unwrap_or_else(|e| panic!("{html}: {e}"));
        assert!(!doc.is_poisoned(), "{html}");
    }
}

#[test]
fn hardening_rewrite_a_length_attribute_set_through_the_api_is_clamped() {
    silence_contained_panics();
    let mut doc = load(
        "<table id=t><tr><td id=d>a b c d</td></tr></table><img id=i><textarea id=x>a</textarea>",
    );
    let t = doc.element_by_id("t").expect("t");
    let d = doc.element_by_id("d").expect("d");
    let i = doc.element_by_id("i").expect("i");
    let x = doc.element_by_id("x").expect("x");
    doc.set_attribute(t, "width", "40000000").expect("sets");
    doc.set_attribute(d, "width", "99999999999").expect("sets");
    doc.set_attribute(i, "hspace", "99999999").expect("sets");
    doc.set_attribute(x, "rows", "1e38").expect("sets");
    assert_eq!(
        doc.attribute(t, "width").expect("attr").as_deref(),
        Some("2097152")
    );
    assert_eq!(
        doc.attribute(x, "rows").expect("attr").as_deref(),
        Some("2097152")
    );
    doc.resolve(0.0).expect("resolves");
    assert!(!doc.is_poisoned());
    // A value in range is stored as written.
    doc.set_attribute(t, "width", "640").expect("sets");
    assert_eq!(
        doc.attribute(t, "width").expect("attr").as_deref(),
        Some("640")
    );
}

#[test]
fn hardening_rewrite_a_srcdoc_with_a_big_length_is_cut_whole_and_the_page_loads() {
    silence_contained_panics();
    let mut doc = load(
        "<iframe srcdoc='&lt;table width=99999999999&gt;&lt;tr&gt;&lt;td&gt;a b&lt;/td&gt;&lt;/tr&gt;&lt;/table&gt;'></iframe>",
    );
    doc.resolve(0.0).expect("resolves");
    assert!(!doc.is_poisoned());
}

/// Text that looks like markup or CSS but is not, which a scan that edits must leave alone.
#[test]
fn hardening_rewrite_text_that_is_not_markup_is_never_edited() {
    let unedited = [
        "<p>href=\"http://[\" src='http://[' width=99999999999 colspan=99999</p>",
        "<!-- <img src=\"http://[\"> <td colspan=99999 width=99999999999> -->",
        "<script>var a = '<img src=\"http://[\"> <td colspan=99999>'; var w = 99999999999;</script>",
        "<textarea><img src=\"http://[\"><table width=99999999999></textarea>",
        "<title><img src=\"http://[\"></title>",
        "<p title='<a href=\"http://[\">'>x</p>",
        "<p data-href=\"http://[\" data-src=\"http://[\" x-width=99999999999>x</p>",
        "<img alt='src=http://[ width=99999999999'>",
        "<style>/* @import \"http://[\"; width:99999999999px */ a{content:'@import \"http://[\"; 1e99px'}</style>",
        "<style>a{background:url(\"http://[\")}b{font-family:K99999999999;color:#99999999}</style>",
        "<noembed><img src=\"http://[\"></noembed>",
        "<xmp><img src=\"http://[\"></xmp>",
        "<table><tr><td>colspan=99999 rowspan=99999</td></tr></table>",
        "<td title='colspan=99999 rowspan=99999'>x</td>",
        "<p>&lt;img src=\"http://[\"&gt;</p>",
    ];
    for html in unedited {
        let report = scan_html(html, &Limits::default(), &base()).expect("scans");
        assert!(report.edits.is_empty(), "edited {html}: {:?}", report.edits);
        assert!(report.refused.is_empty(), "{html}");
        let doc = load(html);
        assert!(doc.take_resource_errors().is_empty(), "{html}");
    }
}

/// Edits land on the offending token and nothing around it.
#[test]
fn hardening_rewrite_a_cut_changes_only_the_attribute_name() {
    let html = "<p>a</p><img data-x=1 src=\"http://[\" alt=\"src=http://[\"><p>b</p>";
    let report = scan_html(html, &Limits::default(), &base()).expect("scans");
    assert_eq!(report.edits.len(), 1);
    let edit = report.edits.first().expect("an edit");
    assert_eq!(html.get(edit.start..edit.end), Some("src"));
    assert_eq!(edit.with, "data-sparklemotion-refused");
}

#[test]
fn hardening_rewrite_a_big_attribute_changes_only_its_digits() {
    let html =
        "<table width='99999999999px' summary='width=99999999999'><tr><td>x</td></tr></table>";
    let report = scan_html(html, &Limits::default(), &base()).expect("scans");
    assert_eq!(report.edits.len(), 1);
    let edit = report.edits.first().expect("an edit");
    assert_eq!(html.get(edit.start..edit.end), Some("99999999999"));
}

#[test]
fn hardening_rewrite_table_spans_are_counted_only_in_real_cells() {
    // None of these has a cell wider than the limit, so they all load.
    for html in [
        "<p>colspan=99999</p>",
        "<!-- <td colspan=99999> --><table><tr><td>a</td></tr></table>",
        "<script>'<td colspan=99999>'</script><table><tr><td>a</td></tr></table>",
        "<table><tr><td title='colspan=99999'>a</td></tr></table>",
        "<table><tr><td data-colspan=99999>a</td></tr></table>",
    ] {
        EngineDocument::from_html(html, EngineOptions::default())
            .unwrap_or_else(|e: EngineError| panic!("{html}: {e}"));
    }
}

fn collect(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, found);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "html" | "htm" | "css"))
        {
            found.push(path);
        }
    }
}

/// Runs over every page and stylesheet under `SPARKLEMOTION_FIXTURE_DIR`, for pages that are not in the
/// repository. A valid document must come through with its `<style>` text and stylesheets byte
/// for byte as written. Skips when the variable is not set.
#[test]
fn hardening_rewrite_real_pages_come_through_byte_for_byte() {
    let Some(dir) = std::env::var_os("SPARKLEMOTION_FIXTURE_DIR") else {
        eprintln!(
            "SPARKLEMOTION_FIXTURE_DIR is not set; skipping the real-page byte-identity check"
        );
        return;
    };
    let mut files = Vec::new();
    collect(Path::new(&dir), &mut files);
    files.sort();
    assert!(!files.is_empty(), "no .html or .css files under {dir:?}");
    let mut problems = Vec::new();
    for path in &files {
        let Ok(source) = std::fs::read_to_string(path) else {
            continue;
        };
        let is_css = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("css"));
        let name = path.display();
        if is_css {
            let mut doc = load("<p>x</p>");
            match doc.add_stylesheet(&source) {
                Ok(style) => {
                    if doc.text_content(style).expect("text") != source {
                        problems.push(format!("{name}: stylesheet text changed"));
                    }
                }
                Err(e) => problems.push(format!("{name}: refused: {e}")),
            }
            continue;
        }
        let doc = match EngineDocument::from_html(&source, EngineOptions::default()) {
            Ok(doc) => doc,
            Err(e) => {
                problems.push(format!("{name}: refused: {e}"));
                continue;
            }
        };
        for text in style_texts(&doc) {
            if !source.contains(&text) {
                problems.push(format!(
                    "{name}: <style> text changed ({} bytes)",
                    text.len()
                ));
            }
        }
        for node in doc.query_selector_all("[style]").expect("query") {
            let value = doc
                .attribute(node, "style")
                .expect("attr")
                .unwrap_or_default();
            // A value with character references is decoded by the parser, so only a value
            // written without any can be compared with the source.
            if !source.contains('&') && !source.contains(&value) {
                problems.push(format!("{name}: style attribute changed: {value:.60}"));
            }
        }
        eprintln!(
            "{name}: {} bytes, byte-identical, selector work {:?}, widest sibling run {}, \
             {} elements, estimate {}",
            source.len(),
            doc.work.work(),
            doc.work.siblings(),
            doc.work.elements(),
            crate::adapters::secondary::engine::selector_work::estimate(
                &doc.work.work(),
                doc.work.siblings(),
                doc.work.elements()
            )
        );
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn hardening_rewrite_a_span_written_with_character_references_is_counted() {
    let html = "<table><tr><td colspan='&#50;000'>a</td></tr></table>";
    assert_eq!(
        tripped(html, Limits::default()),
        Some(LimitKind::TableColumns)
    );
    let html = "<table><tr><td colspan='&#x31;0' rowspan='&#50;'>a</td></tr></table>";
    assert_eq!(tripped(html, Limits::default()), None);
}
