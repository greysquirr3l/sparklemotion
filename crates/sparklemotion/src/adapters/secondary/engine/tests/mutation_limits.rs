//! The mutation API's own limits: a caller that keeps appending must not grow the tree
//! past the node and depth limits the pre-parse scan enforces.

use super::support::page;
use crate::adapters::secondary::engine::{
    EngineDocument, EngineError, EngineOptions, LimitKind, Limits,
};
use crate::domain::ids::NodeId;

fn with_limits(limits: Limits) -> EngineDocument {
    let mut doc = EngineDocument::from_html(
        "<body><div id=root></div></body>",
        EngineOptions::default().with_limits(limits),
    )
    .expect("parses");
    doc.resolve(0.0).expect("resolve");
    doc
}

#[test]
fn appending_past_the_node_limit_is_refused() {
    let limits = Limits::default().with_limit(LimitKind::NodeCount, 20);
    let mut doc = with_limits(limits);
    let root = doc.element_by_id("root").expect("element exists");
    let mut last = root;
    for _ in 0..64 {
        match doc.append_element(last, "div") {
            Ok(node) => last = node,
            Err(EngineError::LimitExceeded {
                limit,
                observed: _,
                max: _,
            }) => {
                assert_eq!(limit, LimitKind::NodeCount);
                return;
            }
            Err(other) => panic!("unexpected error: {other}"),
        }
    }
    panic!("the node limit was never reached");
}

#[test]
fn appending_past_the_depth_limit_is_refused() {
    let limits = Limits::default().with_limit(LimitKind::DomDepth, 10);
    let mut doc = with_limits(limits);
    let root = doc.element_by_id("root").expect("element exists");
    let mut last = root;
    for _ in 0..64 {
        match doc.append_element(last, "div") {
            Ok(node) => last = node,
            Err(EngineError::LimitExceeded {
                limit,
                observed: _,
                max: _,
            }) => {
                assert_eq!(limit, LimitKind::DomDepth);
                return;
            }
            Err(other) => panic!("unexpected error: {other}"),
        }
    }
    panic!("the depth limit was never reached");
}

#[test]
fn appending_text_past_the_node_limit_is_refused() {
    let limits = Limits::default().with_limit(LimitKind::NodeCount, 20);
    let mut doc = with_limits(limits);
    let root = doc.element_by_id("root").expect("element exists");
    for _ in 0..64 {
        match doc.append_text(root, "x") {
            Ok(_) => {}
            Err(EngineError::LimitExceeded {
                limit,
                observed: _,
                max: _,
            }) => {
                assert_eq!(limit, LimitKind::NodeCount);
                return;
            }
            Err(other) => panic!("unexpected error: {other}"),
        }
    }
    panic!("the node limit was never reached");
}

#[test]
fn text_set_under_a_style_element_is_scanned_as_css() {
    let mut doc = page("<body><style id=s></style></body>");
    let style = doc.element_by_id("s").expect("element exists");
    // A sheet whose selector has more descendant combinators than the limit allows is
    // refused.
    let long_selector = format!("{}a{{color:red}}", "a ".repeat(600));
    let err = doc
        .set_text(style, &long_selector)
        .expect_err("the selector is too complex");
    assert!(
        matches!(
            err,
            EngineError::LimitExceeded {
                limit: _,
                observed: _,
                max: _
            }
        ),
        "unexpected error: {err}"
    );
}

#[test]
fn text_set_under_a_style_element_cuts_out_an_unusable_import() {
    let mut doc = page("<body><style id=s></style></body>");
    let style = doc.element_by_id("s").expect("element exists");
    doc.set_text(style, "@import url('http://[');a{color:red}")
        .expect("the rest of the sheet is fine");
    let errors = doc.take_resource_errors();
    assert!(
        !errors.is_empty(),
        "the unusable import is reported: {errors:?}"
    );
}

#[test]
fn an_empty_import_under_a_style_element_does_not_panic() {
    let mut doc = page("<body><style id=s></style></body>");
    let style = doc.element_by_id("s").expect("element exists");
    doc.set_text(style, "@import ;a{color:red}")
        .expect("an import with no target is dropped");
    doc.resolve(0.0).expect("the document still resolves");
}

#[test]
fn text_set_under_a_plain_element_is_not_treated_as_css() {
    let mut doc = page("<body><div id=d></div></body>");
    let div = doc.element_by_id("d").expect("element exists");
    // A long run of selectors is fine as text; only a `<style>` element's text is CSS.
    let text = format!("{}a{{color:red}}", "a".repeat(600));
    doc.set_text(div, &text).expect("text is not CSS");
    assert_eq!(
        doc.attribute(div, "id").expect("reads"),
        Some("d".to_owned())
    );
}

#[test]
fn set_text_refuses_a_node_that_does_not_exist() {
    let mut doc = page("<body></body>");
    let err = doc.set_text(NodeId(9999), "x").expect_err("no such node");
    assert!(matches!(err, EngineError::NodeNotFound(_)), "{err}");
}

#[test]
fn a_selector_bomb_and_a_rule_bomb_set_as_style_text_are_refused() {
    let mut doc = page("<body><style id=s>p{color:red}</style></body>");
    let style = doc.element_by_id("s").expect("element exists");
    // 400 KB: under the stylesheet size limit, over the selector limit.
    let selector_bomb = format!("{}{{color:blue}}", "p ".repeat(200_000));
    let err = doc.set_text(style, &selector_bomb).expect_err("selector");
    assert!(
        matches!(
            err,
            EngineError::LimitExceeded {
                limit: LimitKind::SelectorComplexity,
                observed: _,
                max: _
            }
        ),
        "{err}"
    );
    // 3.6 MB: over the stylesheet size limit.
    let rule_bomb = "p{color:red}".repeat(300_000);
    let err = doc.set_text(style, &rule_bomb).expect_err("size");
    assert!(
        matches!(
            err,
            EngineError::LimitExceeded {
                limit: LimitKind::StylesheetBytes,
                observed: _,
                max: _
            }
        ),
        "{err}"
    );
    // The refused text did not replace the sheet that was there.
    assert_eq!(doc.text_content(style).expect("text"), "p{color:red}");
    // Appending a text node under the style element goes through the same scan.
    let err = doc.append_text(style, &selector_bomb).expect_err("append");
    assert!(
        matches!(
            err,
            EngineError::LimitExceeded {
                limit: _,
                observed: _,
                max: _
            }
        ),
        "{err}"
    );
}

#[test]
fn the_stylesheet_size_limit_is_exact_for_style_text() {
    let limits = Limits::default().with_limit(LimitKind::StylesheetBytes, 100);
    let mut doc = EngineDocument::from_html(
        "<body><style id=s></style></body>",
        EngineOptions::default().with_limits(limits),
    )
    .expect("parses");
    let style = doc.element_by_id("s").expect("element exists");
    let sheet = |len: usize| format!("a{{}}{}", " ".repeat(len - 3));
    doc.set_text(style, &sheet(100)).expect("just under");
    assert!(matches!(
        doc.set_text(style, &sheet(101)),
        Err(EngineError::LimitExceeded {
            limit: LimitKind::StylesheetBytes,
            observed: _,
            max: _
        })
    ));
}

#[test]
fn the_inline_style_limit_is_exact_at_parse_and_for_set_attribute() {
    let limits = Limits::default().with_limit(LimitKind::InlineStyleBytes, 40);
    let value = |len: usize| format!("color:red;{}", " ".repeat(len - 10));
    let page_with = |len: usize| {
        EngineDocument::from_html(
            &format!("<p id=a style='{}'>x</p>", value(len)),
            EngineOptions::default().with_limits(limits),
        )
    };
    assert!(page_with(40).is_ok(), "just under");
    assert!(matches!(
        page_with(41),
        Err(EngineError::LimitExceeded {
            limit: LimitKind::InlineStyleBytes,
            observed: _,
            max: _
        })
    ));

    let mut doc = page_with(40).expect("parses");
    let a = doc.element_by_id("a").expect("element exists");
    doc.set_attribute(a, "style", &value(40))
        .expect("just under");
    assert!(matches!(
        doc.set_attribute(a, "style", &value(41)),
        Err(EngineError::LimitExceeded {
            limit: LimitKind::InlineStyleBytes,
            observed: _,
            max: _
        })
    ));
    assert!(matches!(
        doc.set_attribute(a, "STYLE", &"color:red;".repeat(1_000_000)),
        Err(EngineError::LimitExceeded {
            limit: LimitKind::InlineStyleBytes,
            observed: _,
            max: _
        })
    ));
    doc.set_style_property(a, "color", "red")
        .expect("small value");
    let long = format!("rgb(1 2 3 / {}1)", " ".repeat(60));
    assert!(matches!(
        doc.set_style_property(a, "color", &long),
        Err(EngineError::LimitExceeded {
            limit: LimitKind::InlineStyleBytes,
            observed: _,
            max: _
        })
    ));
}

#[test]
fn a_huge_length_set_through_the_mutation_api_does_not_reach_parley() {
    let mut doc = page("<body><p id=a>some text to break into lines</p></body>");
    let a = doc.element_by_id("a").expect("element exists");
    doc.set_style_property(a, "padding", "1e38px")
        .expect("accepted and clamped");
    doc.set_attribute(a, "style", "zoom:1e38;font-size:1e39px")
        .expect("accepted and clamped");
    doc.resolve(0.0).expect("resolves");
    assert!(!doc.is_poisoned());
}

#[test]
fn removing_and_replacing_nodes_gives_the_budget_back() {
    let limits = Limits::default().with_limit(LimitKind::NodeCount, 30);
    let mut doc = with_limits(limits);
    let root = doc.element_by_id("root").expect("element exists");
    for _ in 0..40 {
        let child = doc.append_element(root, "div").expect("room for one more");
        doc.append_text(child, "x").expect("room for text");
        doc.remove(child).expect("removes");
    }
    // Replacing the children of an element also frees them.
    for _ in 0..40 {
        let child = doc.append_element(root, "div").expect("room");
        doc.append_element(child, "b").expect("room");
        doc.set_text(child, "y").expect("replaces");
        doc.set_text(root, "").expect("empties");
    }
    doc.resolve(0.0).expect("resolves");
}
