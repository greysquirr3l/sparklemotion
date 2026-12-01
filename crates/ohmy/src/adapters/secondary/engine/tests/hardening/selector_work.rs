//! The cascade-cost estimate. Blitz's cascade cannot be interrupted, so a document whose
//! selectors would cost the cascade too much is refused before it runs. The numbers in these
//! tests come from release-build measurements listed in `docs/security.md`.

use super::support::base;
use super::support::{MapLoader, each, options, tripped};
use crate::adapters::secondary::engine::css_scan::scan_css;
use crate::adapters::secondary::engine::{
    EngineDocument, EngineError, EngineOptions, LimitKind, Limits,
};

fn work(css: &str) -> u64 {
    scan_css(css, &Limits::default(), &base())
        .expect("scans")
        .selector_work
}

/// `count` sibling paragraphs under one `div`.
fn siblings(count: usize) -> String {
    format!("<div>{}</div>", "<p>x</p>".repeat(count))
}

#[test]
fn hardening_work_the_shape_of_a_selector_sets_its_weight() {
    // Nothing that measured cheap has any weight.
    for css in [
        "p{color:red}",
        "p + p{color:red}",
        "p > p, p p{color:red}",
        "p:nth-child(2n + 1){color:red}",
        "p:nth-last-child(odd) ~ i:nth-child(2n+1 of .a){color:red}"
            .trim_start_matches("p:nth-last-child(odd) ~ "),
        "p:has(+ p){color:red}",
        "p:has(> a, b){color:red}",
        "div:has(p b i){color:red}",
        "p[a~=b]{color:red}",
        "p::after{content:'a ~ b'}",
        "/* p ~ p */ a{color:red}",
        "@media (min-width:10px){a{color:red}}",
        "p{width:calc(1px + 2px);margin:1px ~ 2px}",
    ] {
        assert_eq!(work(css), 0, "{css}");
    }
    // A `~` outside `:has(` weighs 6 and each selector in a list weighs on its own.
    assert_eq!(work(".x ~ p{color:red}"), 6);
    assert_eq!(work(".x ~ p, .y ~ p ~ i{color:red}"), 6 + 12);
    assert_eq!(work(":is(a ~ b){color:red}"), 6);
    assert_eq!(work(":not(a ~ b){color:red}"), 6);
    assert_eq!(work("@media print{.x ~ p{color:red}}"), 6);
    // A `~` inside `:has(` weighs 16 each.
    assert_eq!(work("p:has(~ p){color:red}"), 16);
    assert_eq!(work("p:has(~ p ~ p){color:blue}"), 32);
    assert_eq!(work("p:has(~ p ~ p ~ p){color:blue}"), 48);
    assert_eq!(work("p:has(~ p + p){color:blue}"), 16);
    assert_eq!(work(":is(p, div):has(~ p ~ p){color:red}"), 32);
    assert_eq!(work("p:has(~ a), p:has(~ b){color:red}"), 32);
    // Stylo reads an escaped name as the name, and so does the estimate.
    assert_eq!(work("p:\\68 as(~ p ~ p){color:blue}"), 32);
}

#[test]
fn hardening_work_the_evaluators_25_byte_attack_is_refused() {
    // 9 500 sibling paragraphs and one rule: 47 s of cascade in a release build.
    let html = format!(
        "<style>p:has(~ p ~ p){{color:blue}}</style>{}",
        siblings(9_500)
    );
    assert_eq!(
        tripped(&html, Limits::default()),
        Some(LimitKind::SelectorWork)
    );
    // Three sibling rules together took 54 s.
    let html = format!(
        "<style>p ~ p ~ p ~ p:nth-last-child(odd){{color:red}} p:has(~ p ~ p){{color:blue}} \
         p:nth-child(n+3):nth-last-child(n+3){{margin:1px}}</style>{}",
        siblings(9_500)
    );
    assert_eq!(
        tripped(&html, Limits::default()),
        Some(LimitKind::SelectorWork)
    );
    // 5 000 paragraphs and the same three rules took 6.6 s.
    let html = format!(
        "<style>p ~ p ~ p ~ p:nth-last-child(odd){{color:red}} p:has(~ p ~ p){{color:blue}}</style>{}",
        siblings(5_000)
    );
    assert_eq!(
        tripped(&html, Limits::default()),
        Some(LimitKind::SelectorWork)
    );
    // A `~` with a rare compound on its left is quadratic too: 4.1 s at 4 000 siblings.
    let html = format!("<style>.nm ~ p{{color:red}}</style>{}", siblings(4_000));
    assert_eq!(
        tripped(&html, Limits::default()),
        Some(LimitKind::SelectorWork)
    );
}

#[test]
fn hardening_work_the_attack_does_not_hide_in_an_escape_or_a_media_rule() {
    let rules = [
        "p:\\68 as(~ p ~ p){color:blue}",
        "@media screen{p:has(~ p ~ p){color:blue}}",
        "@supports (display:block){@media screen{p:has(~ p ~ p){color:blue}}}",
        "p:is(:has(~ p ~ p)){color:blue}",
        "p:HAS(~ p ~ p){color:blue}",
        "p:has(~ /* c */ p ~ p){color:blue}",
    ];
    for css in rules {
        let html = format!("<style>{css}</style>{}", siblings(4_000));
        assert_eq!(
            tripped(&html, Limits::default()),
            Some(LimitKind::SelectorWork),
            "{css}"
        );
    }
}

#[test]
fn hardening_work_a_stylesheet_added_later_is_held_to_the_same_estimate() {
    let mut doc =
        EngineDocument::from_html(&siblings(2_000), EngineOptions::default()).expect("parses");
    let before = doc
        .add_stylesheet("p{color:red}")
        .expect("a plain sheet is fine");
    let error = doc
        .add_stylesheet("p:has(~ p ~ p){color:blue}")
        .expect_err("over budget");
    assert!(
        matches!(
            error,
            EngineError::LimitExceeded {
                limit: LimitKind::SelectorWork,
                ..
            }
        ),
        "{error}"
    );
    // The refusal left the document as it was.
    assert!(!doc.is_poisoned());
    doc.resolve(0.0).expect("resolves");
    assert!(doc.text_content(before).is_ok());
    // One `~` fits at 2 000 siblings: 6 x 2 000^2 is 2.4e7, and the limit is 6e7.
    doc.add_stylesheet(".x ~ p{color:blue}").expect("fits");
    doc.add_stylesheet(".y ~ p{color:blue}").expect("fits");
    assert!(doc.add_stylesheet(".z ~ p, .w ~ p{color:blue}").is_err());
}

#[test]
fn hardening_work_style_text_changed_through_the_api_is_held_to_it() {
    let html = format!("<style>p{{color:red}}</style>{}", siblings(2_800));
    let mut doc = EngineDocument::from_html(&html, EngineOptions::default()).expect("parses");
    let style = doc.query_selector("style").expect("query").expect("style");
    let heavy = "p:has(~ p ~ p){color:blue}";
    for result in [
        doc.set_text(style, heavy),
        doc.append_text(style, heavy).map(drop),
    ] {
        assert!(
            matches!(
                result,
                Err(EngineError::LimitExceeded {
                    limit: LimitKind::SelectorWork,
                    ..
                })
            ),
            "{result:?}"
        );
    }
    // At 2 800 siblings one `~` weighs 4.7e7 and two weigh 9.4e7, so replacing the text swaps
    // its weight and appending adds to it.
    doc.set_text(style, ".a ~ p{color:blue}").expect("fits");
    doc.set_text(style, ".b ~ p{color:blue}")
        .expect("the old weight is dropped");
    assert!(doc.append_text(style, ".c ~ p{color:blue}").is_err());
    // A text node under the style element is held to it as well.
    let text = doc.append_text(style, "p{color:green}").expect("no weight");
    assert!(doc.set_text(text, ".d ~ p{color:red}").is_err());
}

#[test]
fn hardening_work_growing_the_siblings_is_held_to_it() {
    let html = format!(
        "<style>p:has(~ p ~ p){{color:blue}}</style>{}",
        siblings(1_000)
    );
    let mut doc = EngineDocument::from_html(&html, EngineOptions::default()).expect("parses");
    let div = doc.query_selector("div").expect("query").expect("div");
    // 32 x 1369^2 is 59 981 000, under 60 000 000, and 32 x 1370^2 is over.
    let mut added = 0;
    let error = loop {
        match doc.append_element(div, "p") {
            Ok(_) => added += 1,
            Err(e) => break e,
        }
        assert!(added < 2_000, "the growth was never refused");
    };
    assert!(
        matches!(
            error,
            EngineError::LimitExceeded {
                limit: LimitKind::SelectorWork,
                ..
            }
        ),
        "{error}"
    );
    assert_eq!(added, 369);
    assert!(!doc.is_poisoned());
    // Another parent is not affected.
    let body = doc.query_selector("body").expect("query").expect("body");
    assert!(doc.append_element(body, "p").is_ok());
}

#[test]
fn hardening_work_a_sheet_the_loader_returns_counts_too() {
    let loader = MapLoader::new([("/heavy.css", b"p:has(~ p ~ p){color:blue}".to_vec())]);
    let html = format!("<link rel=stylesheet href=heavy.css>{}", siblings(4_000));
    let error = EngineDocument::from_html(&html, options(&loader, Limits::default()))
        .expect_err("over budget");
    assert!(
        matches!(
            error,
            EngineError::LimitExceeded {
                limit: LimitKind::SelectorWork,
                ..
            }
        ),
        "{error}"
    );
    // The same sheet on a short page loads.
    let html = format!("<link rel=stylesheet href=heavy.css>{}", siblings(100));
    let mut doc =
        EngineDocument::from_html(&html, options(&loader, Limits::default())).expect("loads");
    doc.resolve(0.0).expect("resolves");
}

#[test]
fn hardening_work_a_sheet_a_loaded_sheet_imports_is_refused_alone() {
    // The import is read after the page has its siblings, so the sheet itself is turned away
    // with a typed error and the document survives.
    let loader = MapLoader::new([
        ("/a.css", b"@import 'heavy.css'; p{color:red}".to_vec()),
        ("/heavy.css", b"p:has(~ p ~ p){color:blue}".to_vec()),
    ]);
    let html = format!("<link rel=stylesheet href=a.css>{}", siblings(4_000));
    match EngineDocument::from_html(&html, options(&loader, Limits::default())) {
        Err(EngineError::LimitExceeded {
            limit: LimitKind::SelectorWork,
            ..
        }) => {}
        Ok(mut doc) => {
            doc.resolve(0.0).expect("resolves");
            let errors = doc.take_resource_errors();
            assert!(
                errors
                    .iter()
                    .any(|e| e.to_string().contains("max_selector_work")),
                "{errors:?}"
            );
        }
        Err(other) => panic!("{other}"),
    }
}

#[test]
fn hardening_work_legitimate_heavy_pages_are_admitted() {
    // A long list with the sibling and structural selectors real stylesheets use.
    let css = "li + li{margin-top:1px} li:nth-child(odd){color:#eee} li:nth-last-child(2){color:red} \
        li:has(> a){font-weight:bold} li:has(a:hover){color:red} ul:has(li.x){margin:0} \
        h2 + p, h3 + p{margin:0} li:not(:last-child){border-bottom:1px solid} \
        li:first-child, li:last-child{padding:2px} dt ~ dd{margin:0} h1 ~ p{color:#333}";
    let items = each(2_000, |i| format!("<li><a href=#{i}>item {i}</a></li>"));
    let html = format!("<style>{css}</style><ul>{items}</ul>");
    let mut doc = EngineDocument::from_html(&html, EngineOptions::default()).expect("admitted");
    doc.resolve(0.0).expect("resolves");
    // A page with a few hundred siblings may use dozens of sibling selectors.
    let rules = each(40, |i| format!(".k{i} ~ li{{color:#{i:06x}}}"));
    let html = format!(
        "<style>{rules}</style><ul>{}</ul>",
        "<li>x</li>".repeat(300)
    );
    let mut doc = EngineDocument::from_html(&html, EngineOptions::default()).expect("admitted");
    doc.resolve(0.0).expect("resolves");
    // A table of 118 elements with the `:has(` rules a real page uses.
    let rules = each(14, |i| {
        format!("td:has(~ td.c{i}){{color:red}} td:has(> b.x{i}){{color:blue}}")
    });
    let html = format!(
        "<style>{rules}</style><table><tr>{}</tr></table>",
        "<td>x</td>".repeat(118)
    );
    EngineDocument::from_html(&html, EngineOptions::default()).expect("admitted");
}

#[test]
fn hardening_work_unlimited_limits_do_not_estimate() {
    let html = format!(
        "<style>p:has(~ p ~ p){{color:blue}}</style>{}",
        siblings(300)
    );
    let options = EngineOptions::default().with_limits(Limits::unlimited());
    assert!(EngineDocument::from_html(&html, options).is_ok());
}
