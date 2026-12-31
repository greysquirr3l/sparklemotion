//! The cascade-cost estimate. Blitz's cascade cannot be interrupted, so a document whose
//! selectors would cost the cascade too much is refused before it runs. The numbers in these
//! tests come from release-build measurements listed in `docs/security.md`.

use super::support::base;
use super::support::{MapLoader, each, options, tripped};
use crate::adapters::secondary::engine::css_scan::scan_css;
use crate::adapters::secondary::engine::selector_work::{SelectorWork, estimate};
use crate::adapters::secondary::engine::{
    EngineDocument, EngineError, EngineOptions, LimitKind, Limits,
};

fn full(css: &str) -> SelectorWork {
    scan_css(css, &Limits::default(), &base())
        .expect("scans")
        .selector_work
}

/// The weight of the sibling combinators in `css`: what is charged against the square of the
/// siblings.
fn work(css: &str) -> u64 {
    full(css).weight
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
    // A `~` outside `:has(` weighs 240 and each selector in a list weighs on its own.
    assert_eq!(work(".x ~ p{color:red}"), 240);
    assert_eq!(work(".x ~ p, .y ~ p ~ i{color:red}"), 240 + 480);
    assert_eq!(work(":is(a ~ b){color:red}"), 240);
    assert_eq!(work(":not(a ~ b){color:red}"), 240);
    assert_eq!(work("@media print{.x ~ p{color:red}}"), 240);
    // A `~` inside `:has(` weighs 640 each.
    assert_eq!(work("p:has(~ p){color:red}"), 640);
    assert_eq!(work("p:has(~ p ~ p){color:blue}"), 1280);
    assert_eq!(work("p:has(~ p ~ p ~ p){color:blue}"), 1920);
    assert_eq!(work("p:has(~ p + p){color:blue}"), 640);
    assert_eq!(work(":is(p, div):has(~ p ~ p){color:red}"), 1280);
    assert_eq!(work("p:has(~ a), p:has(~ b){color:red}"), 1280);
    // Stylo reads an escaped name as the name, and so does the estimate.
    assert_eq!(work("p:\\68 as(~ p ~ p){color:blue}"), 1280);
}

#[test]
fn hardening_work_the_other_shapes_are_counted_by_selector() {
    let shape = |css: &str| {
        let work = full(css);
        (work.nth, work.adjacent, work.tokens)
    };
    // `:nth-*` alone is counted, however it is spelled, and so is each selector in a list.
    assert_eq!(shape("p:nth-child(2n+1){color:red}"), (1, 0, 6));
    assert_eq!(shape("p:NTH-LAST-OF-TYPE(odd){color:red}").0, 1);
    assert_eq!(
        shape("p:nth-of-type(2), p:nth-last-child(2){color:red}").0,
        2
    );
    assert_eq!(shape("p:not(:nth-child(2n+N)){color:red}").0, 1);
    // `+` and `~` are counted whether or not an `:nth-*` goes with them, and a joined selector is
    // charged as joined only.
    assert_eq!(shape("p + p{color:red}"), (0, 1, 3));
    assert_eq!(shape("p:nth-child(2n+1) + p{color:red}").0, 0);
    assert_eq!(shape("p:nth-child(2n+1) + p{color:red}").1, 1);
    assert_eq!(shape("p:has(+ p){color:red}").1, 1);
    assert_eq!(shape(".x ~ p{color:red}").1, 1);
    // `2n+1` in the argument is an expression and not a combinator.
    assert_eq!(shape("p:nth-child(2n+1){color:red}").1, 0);
    // Tokens are counted for every selector in a list, and not for a declaration's commas or an
    // at-rule's prelude.
    assert_eq!(shape("p, a{color:red}").2, 2);
    assert_eq!(shape("p{font-family:a, b, c;transition:a 1s, b 2s}").2, 1);
    assert_eq!(shape("@media (a), (b){p{color:red}}").2, 1);
    assert_eq!(shape("@font-face{font-family:F}").2, 0);
    assert_eq!(shape("p{color:red}p{color:blue}").2, 2);
}

/// The estimate of a document, or `None` when parsing refused it as over the selector budget.
fn estimated(html: &str) -> Option<u64> {
    match EngineDocument::from_html(html, EngineOptions::default()) {
        Ok(doc) => Some(estimate(
            &doc.work.work(),
            doc.work.siblings(),
            doc.work.elements(),
        )),
        Err(EngineError::LimitExceeded {
            limit: LimitKind::SelectorWork,
            observed: _,
            max: _,
        }) => None,
        Err(other) => panic!("{other}"),
    }
}

/// `count` sibling `<p class=a>` under one `div`, and the style element with `count` rules of
/// `rule(i)`.
fn page(siblings: usize, rules: usize, rule: impl Fn(usize) -> String) -> String {
    format!(
        "<style>{}</style><div>{}</div>",
        each(rules, rule),
        "<p class=a>x</p>".repeat(siblings)
    )
}

#[test]
fn hardening_work_the_evaluators_nth_child_attack_is_refused_by_count() {
    // 2 000 rules (100 KB) over 9 500 siblings took 43 s of cascade with default limits and an
    // estimate of 0. The test asserts on the estimate, not on a clock.
    let nth_adjacent = |i| format!("p.a:not(.z{i}):nth-child(2n+{i}) + p{{color:red}}");
    let plain_nth_adjacent = |i| format!("p:nth-child(2n+{i}) + p{{color:red}}");
    let adjacent = |i| format!("p.a:not(.z{i}) + p{{color:red}}");
    for (name, rule) in [
        ("nth + adjacent", &nth_adjacent as &dyn Fn(usize) -> String),
        ("bare nth + adjacent", &plain_nth_adjacent),
        ("adjacent", &adjacent),
    ] {
        for rules in [2_000, 500, 100] {
            assert_eq!(
                tripped(&page(9_500, rules, rule), Limits::default()),
                Some(LimitKind::SelectorWork),
                "{name}: {rules} rules over 9 500 siblings"
            );
        }
        // A few rules over a wide run, and many rules over a short one, are admitted.
        assert!(
            estimated(&page(9_500, 20, rule)).is_some(),
            "{name}: 20 rules over 9 500 siblings"
        );
        assert!(
            estimated(&page(500, 400, rule)).is_some(),
            "{name}: 400 rules over 500 siblings"
        );
    }
}

#[test]
fn hardening_work_the_nth_child_rules_alone_are_charged_by_node() {
    // 8 000 rules of `p.a:not(.zN):nth-child(2n+N)` over 9 500 siblings took 9 to 11 s: linear
    // in the rules, but not cheap.
    let nth = |i| format!("p.a:not(.z{i}):nth-child(2n+{i}){{color:red}}");
    assert_eq!(
        tripped(&page(9_500, 8_000, nth), Limits::default()),
        Some(LimitKind::SelectorWork)
    );
    assert!(estimated(&page(9_500, 400, nth)).is_some());
    let nth_last = |i| format!("p.a:nth-last-of-type(2n+{i}){{color:red}}");
    assert_eq!(
        tripped(&page(9_500, 8_000, nth_last), Limits::default()),
        Some(LimitKind::SelectorWork)
    );
}

#[test]
fn hardening_work_the_estimate_is_exact_at_its_edge() {
    // The estimate is a counter, so the edge can be found without a clock: the most rules of
    // one shape that fit, and one more that does not.
    let rule = |i| format!("p:nth-child(2n+{i}) + p{{color:red}}");
    let limit = Limits::default().get(LimitKind::SelectorWork);
    // Binary search for the largest count that is admitted.
    let (mut low, mut high) = (1_usize, 4_000_usize);
    assert!(estimated(&page(2_000, low, rule)).is_some());
    assert!(estimated(&page(2_000, high, rule)).is_none());
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        if estimated(&page(2_000, middle, rule)).is_some() {
            low = middle;
        } else {
            high = middle;
        }
    }
    let fits = low;
    let over = estimated(&page(2_000, fits, rule)).expect("fits");
    assert!(over <= u64::try_from(limit).expect("fits"));
    assert!(estimated(&page(2_000, fits + 1, rule)).is_none());
}

#[test]
fn hardening_work_the_estimate_grows_with_siblings_and_with_rules() {
    let css = |rules: usize| each(rules, |i| format!(".a{i} + p{{color:red}}"));
    let at = |siblings: usize, rules: usize| {
        let html = format!(
            "<style>{}</style><div>{}</div>",
            css(rules),
            "<p>x</p>".repeat(siblings)
        );
        estimated(&html).expect("admitted")
    };
    assert!(at(2_000, 10) > at(1_000, 10), "siblings");
    assert!(at(1_000, 20) > at(1_000, 10), "rules");
    // Twice the siblings is more than twice the estimate, for a sibling selector.
    assert!(at(2_000, 10) > 2 * at(1_000, 10));
}

#[test]
fn hardening_work_the_attack_is_refused_wherever_the_sheet_comes_from() {
    let heavy = each(500, |i| {
        format!("p.a:not(.z{i}):nth-child(2n+{i}) + p{{color:red}}")
    });
    let body = format!("<div>{}</div>", "<p class=a>x</p>".repeat(9_500));

    // add_stylesheet
    let mut doc = EngineDocument::from_html(&body, EngineOptions::default()).expect("parses");
    let error = doc.add_stylesheet(&heavy).expect_err("over budget");
    assert!(
        matches!(
            error,
            EngineError::LimitExceeded {
                limit: LimitKind::SelectorWork,
                observed: _,
                max: _
            }
        ),
        "{error}"
    );
    assert!(!doc.is_poisoned());
    doc.add_stylesheet("p.a + p{color:red}")
        .expect("one rule fits");

    // set_text and append_text under a style element
    let html = format!("<style>p{{color:red}}</style>{body}");
    let mut doc = EngineDocument::from_html(&html, EngineOptions::default()).expect("parses");
    let style = doc.query_selector("style").expect("query").expect("style");
    assert!(doc.set_text(style, &heavy).is_err());
    assert!(doc.append_text(style, &heavy).is_err());
    doc.set_text(style, "p.a + p{color:red}")
        .expect("one rule fits");

    // a sheet the loader returns
    let loader = MapLoader::new([("/heavy.css", heavy.clone().into_bytes())]);
    let html = format!("<link rel=stylesheet href=heavy.css>{body}");
    let error = EngineDocument::from_html(&html, options(&loader, Limits::default()))
        .expect_err("over budget");
    assert!(
        matches!(
            error,
            EngineError::LimitExceeded {
                limit: LimitKind::SelectorWork,
                observed: _,
                max: _
            }
        ),
        "{error}"
    );

    // the style element in the source
    assert_eq!(
        tripped(&format!("<style>{heavy}</style>{body}"), Limits::default()),
        Some(LimitKind::SelectorWork)
    );
}

#[test]
fn hardening_work_growing_the_tree_is_held_to_the_rules_times_nodes_estimate() {
    // 300 `+` rules over a short list are fine, and each element appended raises the node
    // count and the sibling run until the estimate is over the budget.
    let html = page(50, 300, |i| format!(".k{i} + p{{color:red}}"));
    let mut doc = EngineDocument::from_html(&html, EngineOptions::default()).expect("parses");
    let div = doc.query_selector("div").expect("query").expect("div");
    let mut added = 0;
    let error = loop {
        match doc.append_element(div, "p") {
            Ok(_) => added += 1,
            Err(e) => break e,
        }
        assert!(added < 19_000, "the growth was never refused");
    };
    assert!(
        matches!(
            error,
            EngineError::LimitExceeded {
                limit: LimitKind::SelectorWork,
                observed: _,
                max: _
            }
        ),
        "{error}"
    );
    assert!(added > 100, "{added}");
    assert!(!doc.is_poisoned());
}

#[test]
fn hardening_work_the_attack_is_refused_quickly_and_without_a_tree() {
    // A refusal at parse costs the scan. Nothing is built, so a hostile sheet of the largest
    // size the limits allow is turned away before Blitz sees the document.
    let heavy = each(20_000, |i| {
        format!("p.a:not(.z{i}):nth-child(2n+{i}) + p{{color:red}}")
    });
    let html = format!(
        "<style>{heavy}</style><div>{}</div>",
        "<p class=a>x</p>".repeat(9_500)
    );
    assert!(html.len() > 1_000_000);
    let error = EngineDocument::from_html(&html, EngineOptions::default());
    assert!(
        matches!(
            error,
            Err(EngineError::LimitExceeded {
                limit: LimitKind::StylesheetBytes | LimitKind::SelectorWork,
                observed: _,
                max: _
            })
        ),
        "{:?}",
        error.err()
    );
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
                observed: _,
                max: _
            }
        ),
        "{error}"
    );
    // The refusal left the document as it was.
    assert!(!doc.is_poisoned());
    doc.resolve(0.0).expect("resolves");
    assert!(doc.text_content(before).is_ok());
    // One `~` fits at 2 000 siblings: 240 x 2 000^2 is 9.6e8, and the limit is 2.4e9.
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
                    observed: _,
                    max: _
                })
            ),
            "{result:?}"
        );
    }
    // At 2 800 siblings one `~` costs 1.9e9 and two cost 3.8e9, so replacing the text swaps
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
        "<style>p:has(~ p), p:has(~ p){{color:blue}}</style>{}",
        siblings(1_000)
    );
    let mut doc = EngineDocument::from_html(&html, EngineOptions::default()).expect("parses");
    let div = doc.query_selector("div").expect("query").expect("div");
    // 1 280 x 1369^2 is 2 398 926 080 and the tokens add a little, so the 1 369th sibling is the
    // one that is refused (1 000 + 368 fit).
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
                observed: _,
                max: _
            }
        ),
        "{error}"
    );
    assert_eq!(added, 368);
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
                observed: _,
                max: _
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
            observed: _,
            max: _,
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
fn hardening_work_a_bootstrap_sized_page_and_a_long_article_are_admitted() {
    // The shapes real sites have, sized past most of them: a 6 000-rule framework sheet over
    // 2 000 elements (every rule a class, descendant, child, `:not`, list or `+`), and a
    // 5 000-paragraph article with 300 rules (a `~` rule over that many siblings is refused by
    // design, see `docs/security.md`). The estimate must be well inside the budget so
    // an ordinary page with more of either is admitted too. Nothing here is timed.
    let budget = u64::try_from(Limits::default().get(LimitKind::SelectorWork)).expect("fits");
    let framework = each(6_000, |i| match i % 8 {
        0 => format!(".c{} {{color:red}}", i % 400),
        1 => format!(".c{} .c{} {{color:red}}", i % 400, (i * 7) % 400),
        2 => format!(".c{} > .c{} {{color:red}}", i % 400, (i * 3) % 400),
        3 => format!("a.c{}:hover {{color:red}}", i % 400),
        4 => format!(".c{}:not(.c{}) {{color:red}}", i % 400, (i * 5) % 400),
        5 => format!("div.c{} span.c{} {{color:red}}", i % 400, (i * 11) % 400),
        6 => format!(".c{}, .c{} {{color:red}}", i % 400, (i * 13) % 400),
        _ => format!(".c{}:nth-child(2n+1) {{color:red}}", i % 400),
    });
    let elements = each(660, |i| {
        format!(
            "<div class='c{} c{}'><span class='c{}'>x</span><a class='c{}'>y</a></div>",
            i % 400,
            (i * 7) % 400,
            (i * 3) % 400,
            (i * 11) % 400
        )
    });
    let html = format!("<style>{framework}</style>{elements}");
    let framework_estimate = estimated(&html).expect("a framework-sized sheet is admitted");
    // The model charges this page about 0.6 s (a release build resolves it in 0.1 s).
    assert!(framework_estimate < budget / 2, "{framework_estimate}");

    // Ten of the 300 rules are `+` rules, which is more than most stylesheets hold.
    let article_rules = each(300, |i| match i % 30 {
        1 => format!("p + p.k{i} {{margin:0}}"),
        2..=5 => format!("p:nth-child(2n+1).k{i} {{color:red}}"),
        6..=10 => format!("p:not(.k{i}) {{color:blue}}"),
        _ => format!("article p.k{i} {{color:red}}"),
    });
    let html = format!(
        "<style>{article_rules}</style><article>{}</article>",
        "<p>words</p>".repeat(5_000)
    );
    let article_estimate = estimated(&html).expect("a long article is admitted");
    assert!(article_estimate < budget / 2, "{article_estimate}");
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
