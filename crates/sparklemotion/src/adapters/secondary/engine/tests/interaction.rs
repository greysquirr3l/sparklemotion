//! The script-free interaction API and DOM mutation.

use super::support::{by_id, page, rect, styled};
use crate::adapters::secondary::engine::EngineError;
use crate::domain::ids::NodeId;

fn height(doc: &crate::adapters::secondary::engine::EngineDocument, id: &str) -> f32 {
    rect(doc, id).size.height.0
}

#[test]
fn attributes_can_be_read_set_removed_and_toggled() {
    let mut doc = page("<body><div id=a title=t></div></body>");
    let a = by_id(&doc, "a");
    assert_eq!(doc.attribute(a, "title").expect("reads"), Some("t".into()));
    doc.set_attribute(a, "title", "u").expect("sets");
    assert_eq!(doc.attribute(a, "TITLE").expect("reads"), Some("u".into()));
    doc.remove_attribute(a, "title").expect("removes");
    assert_eq!(doc.attribute(a, "title").expect("reads"), None);
    doc.remove_attribute(a, "title")
        .expect("removing twice is fine");
    assert!(doc.toggle_attribute(a, "hidden", None).expect("on"));
    assert!(!doc.toggle_attribute(a, "hidden", None).expect("off"));
    assert!(
        doc.toggle_attribute(a, "hidden", Some(true))
            .expect("forced on")
    );
    assert!(
        doc.toggle_attribute(a, "hidden", Some(true))
            .expect("still on")
    );
}

#[test]
fn hidden_attribute_removes_the_box_from_layout() {
    let mut doc = styled("<body><div id=a>text</div></body>", "#a{height:40px}");
    let a = by_id(&doc, "a");
    assert_eq!(height(&doc, "a"), 40.0);
    doc.toggle_attribute(a, "hidden", Some(true))
        .expect("hides");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(height(&doc, "a"), 0.0);
    doc.toggle_attribute(a, "hidden", Some(false))
        .expect("shows");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(height(&doc, "a"), 40.0);
}

#[test]
fn dataset_returns_data_attributes_only() {
    let doc = page("<body><div id=a data-user-name=ada data-n=3 title=x></div></body>");
    let a = by_id(&doc, "a");
    let set = doc.dataset(a).expect("reads");
    assert_eq!(set.len(), 2);
    assert_eq!(set.get("user-name").map(String::as_str), Some("ada"));
    assert_eq!(doc.data(a, "userName").expect("reads"), Some("ada".into()));
    assert_eq!(doc.data(a, "n").expect("reads"), Some("3".into()));
    assert_eq!(doc.data(a, "missing").expect("reads"), None);
}

#[test]
fn class_list_operations_follow_dom_semantics() {
    let mut doc = page("<body><div id=a class='x  y'></div></body>");
    let a = by_id(&doc, "a");
    assert_eq!(doc.classes(a).expect("reads"), ["x", "y"]);
    doc.add_class(a, "z").expect("adds");
    doc.add_class(a, "z").expect("adds twice");
    assert_eq!(doc.classes(a).expect("reads"), ["x", "y", "z"]);
    assert!(!doc.toggle_class(a, "x", None).expect("toggles"));
    assert!(doc.toggle_class(a, "x", None).expect("toggles"));
    assert!(doc.has_class(a, "y").expect("reads"));
    doc.remove_class(a, "y").expect("removes");
    assert!(!doc.has_class(a, "y").expect("reads"));
    assert!(doc.add_class(a, "has space").is_err());
    assert!(doc.add_class(a, "").is_err());
}

#[test]
fn toggling_a_class_changes_which_rules_match() {
    let mut doc = styled(
        "<body><div id=a></div></div></body>",
        "#a{height:10px}#a.open{height:90px}",
    );
    let a = by_id(&doc, "a");
    assert_eq!(height(&doc, "a"), 10.0);
    assert!(doc.toggle_class(a, "open", None).expect("on"));
    assert!(doc.matches(a, "#a.open").expect("matches"));
    doc.resolve(0.0).expect("resolve");
    assert_eq!(height(&doc, "a"), 90.0);
    assert!(!doc.toggle_class(a, "open", None).expect("off"));
    doc.resolve(0.0).expect("resolve");
    assert_eq!(height(&doc, "a"), 10.0);
}

#[test]
fn inline_style_properties_set_and_remove_with_validation() {
    let mut doc = styled("<body><div id=a></div></body>", "#a{height:10px}");
    let a = by_id(&doc, "a");
    doc.set_style_property(a, "height", "33px").expect("sets");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(height(&doc, "a"), 33.0);
    doc.remove_style_property(a, "height").expect("removes");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(height(&doc, "a"), 10.0);
    let err = doc.set_style_property(a, "height", "banana");
    assert!(
        matches!(err, Err(EngineError::InvalidDeclaration { node, property: _, value: _ }) if node == a)
    );
    assert!(matches!(
        doc.set_style_property(a, "he;ight", "1px"),
        Err(EngineError::InvalidName { kind: _, name: _ })
    ));
}

#[test]
fn set_text_replaces_children_without_parsing_markup() {
    let mut doc = page("<body><p id=a>old <b>bold</b></p></body>");
    let a = by_id(&doc, "a");
    doc.set_text(a, "new <i>text</i>").expect("sets");
    assert_eq!(doc.text_content(a).expect("reads"), "new <i>text</i>");
    assert!(doc.query_selector("#a i").expect("parses").is_none());
    doc.set_text(a, "").expect("clears");
    assert_eq!(doc.text_content(a).expect("reads"), "");
}

#[test]
fn append_and_remove_change_the_tree_and_invalidate_ids() {
    let mut doc = styled("<body><ul id=list></ul></body>", "li{height:10px}");
    let list = by_id(&doc, "list");
    let li = doc.append_element(list, "li").expect("appends");
    doc.append_text(li, "item").expect("text");
    doc.set_attribute(li, "id", "one").expect("id");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(doc.query_selector_all("#list li").expect("parses"), [li]);
    assert_eq!(height(&doc, "one"), 10.0);
    doc.remove(li).expect("removes");
    assert!(matches!(doc.attribute(li, "id"), Err(EngineError::NodeNotFound(n)) if n == li));
    assert!(doc.query_selector("li").expect("parses").is_none());
    assert!(matches!(
        doc.append_element(list, "Bad Tag"),
        Err(EngineError::InvalidName { kind: _, name: _ })
    ));
}

#[test]
fn bad_ids_selectors_and_roots_are_typed_errors() {
    let mut doc = page("<body>text</body>");
    let missing = NodeId(u64::MAX);
    assert!(matches!(
        doc.add_class(missing, "a"),
        Err(EngineError::NodeNotFound(_))
    ));
    assert!(matches!(
        doc.query_selector("div["),
        Err(EngineError::InvalidSelector { selector: _ })
    ));
    let root = doc.root().expect("root");
    assert!(matches!(doc.remove(root), Err(EngineError::RootNode(_))));
    let body = doc.query_selector("body").expect("parses").expect("body");
    let text = doc.append_text(body, "t").expect("text");
    assert!(matches!(
        doc.set_attribute(text, "a", "b"),
        Err(EngineError::NotAnElement(_))
    ));
}

#[test]
fn removed_then_readded_animation_class_restarts_the_animation() {
    let css = "@keyframes fade{from{opacity:0}to{opacity:1}}\
               #a{opacity:1}#a.run{animation:fade 1s linear both}";
    let mut doc = styled("<body><div id=a>x</div></body>", css);
    let a = by_id(&doc, "a");
    let opacity = |doc: &crate::adapters::secondary::engine::EngineDocument| -> f32 {
        doc.computed_style(a, "opacity")
            .expect("computed")
            .parse()
            .expect("number")
    };
    doc.add_class(a, "run").expect("starts");
    doc.flush_styles(10.0).expect("resolve");
    doc.flush_styles(10.5).expect("resolve");
    let midway = opacity(&doc);
    assert!((midway - 0.5).abs() < 0.1, "half way through: {midway}");
    // Without a flush between remove and add the restyle sees no change and the animation
    // keeps running. With one it is cancelled and starts again.
    doc.remove_class(a, "run").expect("stops");
    doc.flush_styles(10.6).expect("resolve");
    doc.add_class(a, "run").expect("restarts");
    doc.flush_styles(10.6).expect("resolve");
    doc.flush_styles(10.7).expect("resolve");
    let restarted = opacity(&doc);
    assert!(restarted < 0.3, "began again around 10.6: {restarted}");
}

#[test]
fn without_a_flush_between_remove_and_add_the_animation_does_not_restart() {
    // The negative control for the test above: the same steps minus the flush in the middle.
    // If this stopped holding, the positive test would no longer prove the flush matters.
    let css = "@keyframes fade{from{opacity:0}to{opacity:1}}\
               #a{opacity:1}#a.run{animation:fade 1s linear both}";
    let mut doc = styled("<body><div id=a>x</div></body>", css);
    let a = by_id(&doc, "a");
    doc.add_class(a, "run").expect("starts");
    doc.flush_styles(10.0).expect("resolve");
    doc.flush_styles(10.5).expect("resolve");
    doc.remove_class(a, "run").expect("stops");
    doc.add_class(a, "run").expect("adds back");
    doc.flush_styles(10.6).expect("resolve");
    doc.flush_styles(10.7).expect("resolve");
    let opacity: f32 = doc
        .computed_style(a, "opacity")
        .expect("computed")
        .parse()
        .expect("number");
    assert!(
        opacity > 0.5,
        "still running from 10.0, so around 0.7, not restarted: {opacity}"
    );
}
