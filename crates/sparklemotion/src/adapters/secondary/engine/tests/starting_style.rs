//! `@starting-style`: elements that appear transition from their starting values.

use super::support::{by_id, shown_opacity, styled};
use crate::adapters::secondary::engine::EngineDocument;

fn opacity(doc: &EngineDocument, id: &str) -> f32 {
    doc.computed_style(by_id(doc, id), "opacity")
        .expect("styled")
        .parse()
        .expect("a number")
}

#[test]
fn animation_an_element_transitions_in_from_its_starting_style_on_first_style() {
    let mut doc = styled(
        "<div id=t></div>",
        "#t{width:10px;height:10px;opacity:1;transition:opacity 1s linear}\
         @starting-style{#t{opacity:0}}",
    );
    assert_eq!(opacity(&doc, "t"), 0.0, "starts from the starting style");
    doc.resolve(0.5).expect("resolve");
    assert!((opacity(&doc, "t") - 0.5).abs() < 1e-6);
    doc.resolve(1.0).expect("resolve");
    assert_eq!(opacity(&doc, "t"), 1.0);
}

#[test]
fn animation_a_nested_starting_style_applies_to_its_rule() {
    let mut doc = styled(
        "<div id=t></div><div id=u></div>",
        "div{width:10px;height:10px}\
         #t{opacity:1;transition:opacity 1s linear;@starting-style{opacity:0}}\
         #u{opacity:1;transition:opacity 1s linear}",
    );
    doc.resolve(0.25).expect("resolve");
    assert!((opacity(&doc, "t") - 0.25).abs() < 1e-6);
    assert_eq!(opacity(&doc, "u"), 1.0, "no starting style, no transition");
}

#[test]
fn animation_an_element_that_stops_being_display_none_transitions_in_and_only_then() {
    let mut doc = styled(
        "<div id=t></div>",
        "#t{width:10px;height:10px;display:none;opacity:1;transition:opacity 1s linear}\
         #t.open{display:block}\
         @starting-style{#t.open{opacity:0}}",
    );
    let t = by_id(&doc, "t");
    doc.resolve(5.0).expect("resolve");
    doc.add_class(t, "open").expect("opens");
    doc.resolve(5.0).expect("resolve");
    // The element was styled before, so Sparklemotion runs its opacity transition as a binding.
    assert_eq!(shown_opacity(&doc, "t", 5.0), 0.0);
    doc.resolve(5.5).expect("resolve");
    assert!((shown_opacity(&doc, "t", 5.5) - 0.5).abs() < 1e-6);
    doc.resolve(6.0).expect("resolve");
    // Shown already: an edit elsewhere does not start it again.
    doc.set_attribute(t, "title", "x").expect("sets");
    doc.resolve(6.0).expect("resolve");
    assert_eq!(shown_opacity(&doc, "t", 6.0), 1.0);
    assert_eq!(
        doc.attribute(t, "data-sparklemotion-starting")
            .expect("reads"),
        None
    );
}

#[test]
fn animation_allow_discrete_keeps_a_closing_element_shown_until_it_has_faded() {
    let mut doc = styled(
        "<div id=t class=open></div>",
        "#t{width:10px;height:10px;display:none;opacity:0;\
         transition:opacity 1s linear, display 1s allow-discrete}\
         #t.open{display:block;opacity:1}",
    );
    let t = by_id(&doc, "t");
    let display = |doc: &EngineDocument| doc.computed_style(t, "display").expect("styled");
    doc.resolve(5.0).expect("resolve");
    doc.remove_class(t, "open").expect("closes");
    doc.resolve(5.0).expect("resolve");
    assert_eq!((display(&doc).as_str(), opacity(&doc, "t")), ("block", 1.0));
    assert!(doc.is_animating(), "frames keep coming while it leaves");
    doc.resolve(5.25).expect("resolve");
    assert_eq!(display(&doc), "block");
    assert!(
        (opacity(&doc, "t") - 0.75).abs() < 1e-6,
        "{}",
        opacity(&doc, "t")
    );
    doc.resolve(5.75).expect("resolve");
    assert!((opacity(&doc, "t") - 0.25).abs() < 1e-6);
    doc.resolve(6.0).expect("resolve");
    assert_eq!(
        display(&doc),
        "none",
        "gone once the display transition ends"
    );
    assert!(!doc.is_animating());
    assert_eq!(
        doc.attribute(t, "style").expect("reads"),
        None,
        "no override left"
    );
}

#[test]
fn animation_without_allow_discrete_a_closing_element_goes_at_once() {
    let mut doc = styled(
        "<div id=t class=open></div>",
        "#t{width:10px;height:10px;display:none;opacity:0;transition:opacity 1s linear, display 1s}\
         #t.open{display:block;opacity:1}",
    );
    let t = by_id(&doc, "t");
    doc.resolve(5.0).expect("resolve");
    doc.remove_class(t, "open").expect("closes");
    doc.resolve(5.0).expect("resolve");
    assert_eq!(doc.computed_style(t, "display").expect("styled"), "none");
}
