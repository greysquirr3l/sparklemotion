//! The application handlers driving the engine through their port traits.

use crate::adapters::secondary::engine::{EngineDocument, EngineOptions, EngineParser};
use crate::application::apply_mutation::{Mutation, apply_mutation};
use crate::application::build_frame::build_frame;
use crate::application::hit_test::target_at;
use crate::application::load_document::{DocumentSource, load_document};
use crate::application::set_environment::{apply_theme, move_hover};
use crate::domain::geometry::{Point, Px};
use crate::domain::viewport::MediaFeatures;

#[test]
fn handlers_load_frame_mutate_and_hit_test_through_the_engine() {
    let parser = EngineParser::new(EngineOptions::default());
    let source = DocumentSource {
        html: "<body><div id=a class=hit></div><div id=b></div></body>",
        base_url: Some("file:///app/index.html"),
        stylesheets: &["html,body{margin:0}#a,#b{height:20px;color:var(--c)}p{height:7px}"],
    };
    let mut doc = load_document(&parser, &source).expect("loads");
    let root = doc.root().expect("root");
    apply_theme(&mut doc, root, &[("--c", "rgb(1, 2, 3)")]).expect("themes");

    let frame = build_frame(&mut doc, MediaFeatures::default(), 0.0).expect("frame");
    let a = doc.element_by_id("a").expect("a");
    let b = doc.element_by_id("b").expect("b");
    assert_eq!(frame.rect_of(b).map(|r| r.origin.y), Some(Px(20.0)));
    assert_eq!(
        doc.computed_style(a, "color").expect("computed"),
        "rgb(1, 2, 3)"
    );

    let at = |y| Point::new(Px(5.0), Px(y));
    assert_eq!(target_at(&doc, at(5.0), None).expect("ok"), Some(a));
    assert_eq!(target_at(&doc, at(5.0), Some(".hit")).expect("ok"), Some(a));
    assert_eq!(target_at(&doc, at(25.0), Some(".hit")).expect("ok"), None);
    assert!(target_at(&doc, at(5.0), Some("[")).is_err());

    move_hover(&mut doc, None, Some(a)).expect("hover");
    move_hover(&mut doc, Some(a), Some(b)).expect("move");

    let made = apply_mutation(
        &mut doc,
        &Mutation::Append {
            parent: b,
            tag: "p".into(),
        },
    )
    .expect("appends")
    .expect("new node");
    apply_mutation(
        &mut doc,
        &Mutation::SetText {
            node: made,
            text: "hi".into(),
        },
    )
    .expect("text");
    apply_mutation(
        &mut doc,
        &Mutation::SetAttribute {
            node: made,
            name: "id".into(),
            value: "c".into(),
        },
    )
    .expect("attr");
    let frame = build_frame(&mut doc, MediaFeatures::default(), 0.1).expect("frame");
    assert!(frame.rect_of(made).is_some_and(|r| r.size.height.0 > 0.0));
    apply_mutation(
        &mut doc,
        &Mutation::RemoveAttribute {
            node: made,
            name: "id".into(),
        },
    )
    .expect("removes");
    apply_mutation(&mut doc, &Mutation::Remove { node: made }).expect("removes node");
    assert!(doc.query_selector("p").expect("parses").is_none());
}

const NESTED: &str = "<body>\
    <div class=b id=p style='height:30px'><span id=inner style='display:block;height:10px'></span></div>\
    <div class=b id=q style='height:30px'></div>\
    </body>";

fn nested() -> crate::adapters::secondary::engine::EngineDocument {
    let mut doc = EngineDocument::from_html(NESTED, EngineOptions::default()).expect("parses");
    doc.add_stylesheet("html,body{margin:0;padding:0}")
        .expect("reset");
    doc.resolve(0.0).expect("resolve");
    doc
}

#[test]
fn target_at_finds_the_second_of_two_matching_elements() {
    let doc = nested();
    let q = doc.element_by_id("q").expect("q");
    let on_q = Point::new(Px(5.0), Px(35.0));
    assert_eq!(doc.node_at_point(on_q), Ok(Some(q)));
    assert_eq!(target_at(&doc, on_q, Some(".b")).expect("ok"), Some(q));
}

#[test]
fn target_at_walks_up_from_a_nested_element_to_the_matching_ancestor() {
    let doc = nested();
    let (p, inner) = (
        doc.element_by_id("p").expect("p"),
        doc.element_by_id("inner").expect("inner"),
    );
    let on_inner = Point::new(Px(5.0), Px(5.0));
    assert_eq!(target_at(&doc, on_inner, None).expect("ok"), Some(inner));
    assert_eq!(target_at(&doc, on_inner, Some(".b")).expect("ok"), Some(p));
    assert_eq!(
        target_at(&doc, on_inner, Some("span")).expect("ok"),
        Some(inner)
    );
    assert_eq!(target_at(&doc, on_inner, Some(".nope")).expect("ok"), None);
}

#[test]
fn parent_element_stops_at_the_root_element() {
    let doc = nested();
    let root = doc.root().expect("root");
    assert_eq!(doc.parent_element(root), None);
    let p = doc.element_by_id("p").expect("p");
    assert_eq!(
        doc.parent_element(p),
        doc.query_selector("body").expect("parses")
    );
}
