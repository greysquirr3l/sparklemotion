//! The estimate that charges each rule for the elements it is tried on. The shapes and the
//! counts come from release-build measurements listed in `docs/security.md`; nothing here is
//! timed.

use super::support::{MapLoader, each, options, tripped};
use crate::adapters::secondary::engine::rule_reader::read;
use crate::adapters::secondary::engine::{
    EngineDocument, EngineError, EngineOptions, LimitKind, Limits,
};

const REFUSED: Option<LimitKind> = Some(LimitKind::SelectorWork);

/// `count` sibling paragraphs, each with a class of its own, so no two can share a style.
fn wide(count: usize) -> String {
    format!(
        "<div>{}</div>",
        each(count, |i| format!("<p class='a u{i}'>x</p>"))
    )
}

/// The same paragraphs at the bottom of `depth` nested elements.
fn deep(depth: usize, count: usize) -> String {
    format!(
        "{}{}{}",
        "<div class=a>".repeat(depth),
        wide(count),
        "</div>".repeat(depth)
    )
}

fn page(rules: usize, rule: &str, body: &str) -> String {
    let css = each(rules, |i| {
        format!("{}{{color:red}}", rule.replace("$N", &i.to_string()))
    });
    format!("<style>{css}</style>{body}")
}

fn parsed(html: &str) -> EngineDocument {
    EngineDocument::from_html(html, EngineOptions::default()).expect("admitted")
}

fn estimate(html: &str) -> u64 {
    parsed(html).work.rule_estimate()
}

#[test]
fn hardening_rules_that_look_at_a_neighbour_are_refused_over_a_wide_list() {
    // About 20 ms a rule over 9 500 siblings, and none of it was charged.
    for rule in [
        "p.a:last-child:not(.z$N)",
        "p.a:first-child:not(.z$N)",
        "p.a:only-child:not(.z$N)",
        "p.a:not(:first-child):not(.z$N)",
        "p.a:LAST-CHILD:not(.z$N)",
        "p.a:l\\61st-child:not(.z$N)",
        ":is(p.a:last-child):not(.z$N)",
        "@media screen{p.a:last-child:not(.z$N){color:red}} q",
    ] {
        assert_eq!(
            tripped(&page(800, rule, &wide(9_500)), Limits::default()),
            REFUSED,
            "{rule}"
        );
        // The same rules are nothing over a list of ordinary length.
        assert_eq!(
            tripped(&page(800, rule, &wide(200)), Limits::default()),
            None,
            "{rule}"
        );
    }
}

#[test]
fn hardening_rules_with_has_are_refused_before_they_fill_the_memory() {
    // Each keeps an answer for each element: 14 000 rules would hold about 6 GB.
    for rule in [
        "p:has(> p.z$N)",
        "p:has(p p.z$N)",
        "p:not(:has(.z$N))",
        ":has(.z$N)",
    ] {
        assert_eq!(
            tripped(&page(3_000, rule, &wide(9_500)), Limits::default()),
            REFUSED,
            "{rule}"
        );
    }
    // 2.7 s for one rule: a hundred ancestors each search the whole subtree.
    let nested = page(1, "div:has(p.a:not(.a):not(.z$N))", &deep(100, 9_000));
    assert_eq!(tripped(&nested, Limits::default()), REFUSED);
    let shallow = page(1, "div:has(p.a:not(.a):not(.z$N))", &deep(5, 500));
    assert_eq!(tripped(&shallow, Limits::default()), None);
}

#[test]
fn hardening_rules_that_climb_a_deep_tree_are_refused() {
    // 40 to 60 ms a rule under a hundred ancestors.
    for rule in [
        ".a:not(.a) p.a:not(.z$N)",
        ".a.u1 p.a",
        "p.a:not(.q$N .a)",
        ".a:nth-child(3n) p.a:not(.z$N)",
        ".a:last-child:not(.a) p.a:not(.z$N)",
    ] {
        let html = page(300, rule, &deep(100, 9_000));
        assert_eq!(tripped(&html, Limits::default()), REFUSED, "{rule}");
        let html = page(300, rule, &deep(8, 200));
        assert_eq!(tripped(&html, Limits::default()), None, "{rule}");
    }
}

#[test]
fn hardening_rules_that_walk_inside_a_has_are_refused_over_a_short_list() {
    // 25 bytes: 4.7 s over 500 siblings, and over 45 s over 1 000.
    for rule in ["p:has(~ .q ~ p)", "p:has(~ p:not(.a) ~ p:not(.z$N))"] {
        for siblings in [500, 1_000] {
            let html = page(1, rule, &wide(siblings));
            assert_eq!(
                tripped(&html, Limits::default()),
                REFUSED,
                "{rule}: {siblings}"
            );
        }
        assert_eq!(
            tripped(&page(1, rule, &wide(100)), Limits::default()),
            None,
            "{rule}"
        );
    }
}

#[test]
fn hardening_rules_that_only_match_are_refused_in_great_numbers() {
    // 0.6 ms a rule when no two elements can share a style.
    for rule in ["p", ".a", "*", "p.a:not(.z$N)"] {
        assert_eq!(
            tripped(&page(10_000, rule, &wide(9_500)), Limits::default()),
            REFUSED,
            "{rule}"
        );
        assert_eq!(
            tripped(&page(300, rule, &wide(9_500)), Limits::default()),
            None,
            "{rule}"
        );
    }
}

#[test]
fn hardening_rules_are_charged_only_for_the_elements_they_are_tried_on() {
    // Stylo files a rule under the last compound's id, else class, else tag.
    for rule in [
        ".z$N",
        "p.z$N",
        ".a > .z$N:last-child",
        "p ~ #z$N",
        "p:has(p) em",
        "p + p > .z$N",
    ] {
        assert_eq!(estimate(&page(10, rule, &wide(500))), 0, "{rule}");
    }
    // Two elements of 2 002 carry the name.
    let body = format!("{}<em>x</em><em>y</em>", wide(2_000));
    let few = estimate(&page(50, "em:last-child", &body));
    let many = estimate(&page(50, "p:last-child", &body));
    assert!(few > 0 && few * 100 < many, "{few} {many}");
    // A neighbour costs what the element's own list is long, not the longest one there is.
    let own = format!("{}{}", wide(2_000), "<div><b>x</b></div>".repeat(100));
    let alone = estimate(&page(1, "b ~ b", &own));
    assert!(alone < 100 * 1_000, "{alone}");
    // A name written with an escape or in another case is the same name.
    for rule in ["\\70:last-child", "P:last-child"] {
        assert_eq!(estimate(&page(50, rule, &body)), many, "{rule}");
    }
}

#[test]
fn hardening_rules_whitespace_around_a_combinator_changes_nothing() {
    for (tight, loose) in [
        ("p>p{}", "p > p{}"),
        ("p+p{}", " p  +  p {}"),
        ("p~p{}", "p ~ p{}"),
        (":has(>p){}", ":has( > p ){}"),
        ("p p{}", "p   p{}"),
    ] {
        assert_eq!(read(tight), read(loose), "{loose}");
    }
    assert_ne!(read("p p{}"), read("p>p{}"));
    // A comment is no combinator, and the parts of a declaration are no selector.
    assert_eq!(read("p/**/.a{}"), read("p.a{}"));
    assert_eq!(read("p{color:red;margin:1px + 2px}"), read("p{}"));
    assert_eq!(
        read("@keyframes x{from{top:0}50%{top:1px}}@font-face{src:a}"),
        read("")
    );
    assert_eq!(read("@layer a{@media (b){p{}}}"), read("p{}"));
}

#[test]
fn hardening_rules_nested_in_another_cost_what_that_one_costs_too() {
    assert_eq!(read(".b:last-child{.a{}}"), {
        let mut both = read(".b:last-child{}");
        both.add(&read(".b:last-child .a{}"));
        both
    });
    // One dear parent and hundreds of cheap children.
    let children = each(600, |i| format!("&:not(.z{i}){{color:red}}"));
    let html = format!("<style>p.a:last-child{{{children}}}</style>{}", wide(9_500));
    assert_eq!(tripped(&html, Limits::default()), REFUSED);
    // Every `&` stands for the whole parent, so nesting doubles it each time.
    let bomb = format!("p{}{}", "{&:is(&)".repeat(28), "}".repeat(28));
    let html = format!("<style>{bomb}</style>{}", wide(500));
    assert_eq!(tripped(&html, Limits::default()), REFUSED);
}

#[test]
fn hardening_rules_an_unknown_pseudo_class_is_charged_as_a_dear_one() {
    assert_eq!(read("p:some-new-thing{}"), read("p:last-child{}"));
    assert_ne!(read("p:hover{}"), read("p:last-child{}"));
}

#[test]
fn hardening_rules_can_be_taken_away_again() {
    let first = read("p:last-child, .a:has(> b) i{} #x ~ p{}");
    let mut both = first.clone();
    let second = read(".a:has(> b), p + p{} * {}");
    both.add(&second);
    both.take(&second);
    assert_eq!(both, first);
}

#[test]
fn hardening_rules_follow_a_document_that_changes() {
    let refused = |result: Result<(), EngineError>| {
        matches!(
            result,
            Err(EngineError::LimitExceeded {
                limit: LimitKind::SelectorWork,
                observed: _,
                max: _
            })
        )
    };
    // Nothing carries the class, so the rules are free, until every paragraph does.
    let css = each(400, |i| format!(".late:last-child:not(.z{i}){{color:red}}"));
    let mut doc = parsed(&format!("<style>{css}</style>{}", wide(9_500)));
    doc.resolve(0.0).expect("resolves");
    let paragraphs = doc.query_selector_all("p").expect("query");
    for paragraph in &paragraphs {
        doc.add_class(*paragraph, "late").expect("adds");
    }
    assert!(refused(doc.resolve(0.1)));
    assert!(!doc.is_poisoned());
    // Taking the class off again puts it right: the count does not only grow.
    for paragraph in &paragraphs {
        doc.remove_class(*paragraph, "late").expect("removes");
    }
    doc.resolve(0.2).expect("resolves");
    // A sheet added later is refused on its own, and the document goes on.
    let heavy = each(400, |i| format!("p.a:last-child:not(.z{i}){{color:red}}"));
    assert!(refused(doc.add_stylesheet(&heavy).map(drop)));
    doc.resolve(0.3).expect("resolves");
}

#[test]
fn hardening_rules_from_a_loader_are_held_to_it() {
    let heavy = each(400, |i| format!("p.a:last-child:not(.z{i}){{color:red}}"));
    let loader = MapLoader::new([("/heavy.css", heavy.into_bytes())]);
    let load = |count| {
        let html = format!("<link rel=stylesheet href=heavy.css>{}", wide(count));
        EngineDocument::from_html(&html, options(&loader, Limits::default())).map(drop)
    };
    assert!(load(9_500).is_err());
    load(100).expect("a short page loads it");
}
