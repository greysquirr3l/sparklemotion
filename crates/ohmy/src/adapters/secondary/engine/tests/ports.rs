//! The application handlers driving the engine through their port traits.

use crate::adapters::secondary::engine::{EngineOptions, EngineParser};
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

    let frame = build_frame(&mut doc, MediaFeatures::default(), 0.0);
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
    let frame = build_frame(&mut doc, MediaFeatures::default(), 0.1);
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
