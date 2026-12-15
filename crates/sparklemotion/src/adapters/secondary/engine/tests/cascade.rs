//! The cascade: specificity, inheritance, custom properties, states, media.

use super::support::{by_id, styled};
use crate::domain::element_state::ElementState;

fn color(doc: &crate::adapters::secondary::engine::EngineDocument, id: &str) -> String {
    doc.computed_style(by_id(doc, id), "color")
        .expect("computed")
}

#[test]
fn higher_specificity_wins_regardless_of_order() {
    let doc = styled(
        "<body><p id=a class=c>x</p><p class=c id=b>x</p></body>",
        "#a{color:rgb(1,2,3)}.c{color:rgb(4,5,6)}p{color:rgb(7,8,9)}",
    );
    assert_eq!(color(&doc, "a"), "rgb(1, 2, 3)");
    assert_eq!(color(&doc, "b"), "rgb(4, 5, 6)");
}

#[test]
fn later_rule_wins_at_equal_specificity_and_important_beats_both() {
    let doc = styled(
        "<body><p id=a>x</p><p id=b>x</p></body>",
        "p{color:rgb(1,1,1)}p{color:rgb(2,2,2)}#b{color:rgb(3,3,3)!important}#b{color:rgb(9,9,9)}",
    );
    assert_eq!(color(&doc, "a"), "rgb(2, 2, 2)");
    assert_eq!(color(&doc, "b"), "rgb(3, 3, 3)");
}

#[test]
fn inherited_properties_flow_down_and_others_do_not() {
    let doc = styled(
        "<body><div id=outer><span id=inner>x</span></div></body>",
        "#outer{color:rgb(10,20,30);border:2px solid red}",
    );
    assert_eq!(color(&doc, "inner"), "rgb(10, 20, 30)");
    let width = doc
        .computed_style(by_id(&doc, "inner"), "border-top-width")
        .expect("computed");
    assert_eq!(width, "0px");
}

#[test]
fn custom_properties_cascade_inherit_and_resolve_in_var() {
    let doc = styled(
        "<body><div id=a><p id=b>x</p></div><p id=c>x</p></body>",
        ":root{--brand:rgb(5,6,7)}#a{--brand:rgb(8,9,10)}p{color:var(--brand)}",
    );
    assert_eq!(color(&doc, "b"), "rgb(8, 9, 10)");
    assert_eq!(color(&doc, "c"), "rgb(5, 6, 7)");
}

#[test]
fn custom_properties_can_be_set_from_rust_for_theming() {
    let mut doc = styled(
        "<body><p id=a>x</p></body>",
        ":root{--brand:rgb(1,1,1)}p{color:var(--brand)}",
    );
    let root = doc.root().expect("root");
    doc.set_custom_property(root, "--brand", "rgb(200, 100, 50)")
        .expect("sets");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(color(&doc, "a"), "rgb(200, 100, 50)");
    doc.remove_custom_property(root, "--brand")
        .expect("removes");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(color(&doc, "a"), "rgb(1, 1, 1)");
    assert!(doc.set_custom_property(root, "brand", "red").is_err());
}

#[test]
fn hover_follows_the_state_the_caller_supplies() {
    let mut doc = styled(
        "<body><p id=a>x</p></body>",
        "p{color:rgb(1,1,1)}p:hover{color:rgb(2,2,2)}",
    );
    let a = by_id(&doc, "a");
    assert_eq!(color(&doc, "a"), "rgb(1, 1, 1)");
    doc.set_state(a, ElementState::Hover, true).expect("sets");
    assert!(doc.has_state(a, ElementState::Hover).expect("reads"));
    doc.resolve(0.0).expect("resolve");
    assert_eq!(color(&doc, "a"), "rgb(2, 2, 2)");
    doc.set_state(a, ElementState::Hover, false)
        .expect("clears");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(color(&doc, "a"), "rgb(1, 1, 1)");
}

#[test]
fn active_focus_checked_and_disabled_states_drive_their_pseudo_classes() {
    let mut doc = styled(
        "<body><button id=b>x</button><input id=c type=checkbox><div id=d></div></body>",
        "button{color:rgb(1,1,1)}button:active{color:rgb(2,2,2)}\
         button:focus{color:rgb(3,3,3)}button:disabled{color:rgb(4,4,4)}\
         input{color:rgb(1,1,1)}input:checked{color:rgb(5,5,5)}",
    );
    let (b, c, d) = (by_id(&doc, "b"), by_id(&doc, "c"), by_id(&doc, "d"));
    doc.set_state(b, ElementState::Active, true)
        .expect("active");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(color(&doc, "b"), "rgb(2, 2, 2)");
    doc.set_state(b, ElementState::Active, false)
        .expect("active off");
    doc.set_state(b, ElementState::Focus, true).expect("focus");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(color(&doc, "b"), "rgb(3, 3, 3)");
    doc.set_state(b, ElementState::Disabled, true)
        .expect("disabled");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(color(&doc, "b"), "rgb(4, 4, 4)");
    doc.set_state(c, ElementState::Checked, true)
        .expect("checked");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(color(&doc, "c"), "rgb(5, 5, 5)");
    assert!(doc.set_state(d, ElementState::Disabled, true).is_err());
}

#[test]
fn color_scheme_from_the_caller_selects_media_rules() {
    use crate::domain::viewport::{ColorScheme, MediaFeatures};
    let mut doc = styled(
        "<body><p id=a>x</p></body>",
        "p{color:rgb(1,1,1)}@media (prefers-color-scheme: dark){p{color:rgb(9,9,9)}}",
    );
    assert_eq!(color(&doc, "a"), "rgb(1, 1, 1)");
    doc.set_media(MediaFeatures {
        color_scheme: ColorScheme::Dark,
        ..MediaFeatures::default()
    })
    .expect("media");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(color(&doc, "a"), "rgb(9, 9, 9)");
}

#[test]
fn resolution_media_feature_follows_the_scale() {
    use crate::domain::geometry::{Px, Scale};
    use crate::domain::viewport::{MediaFeatures, Viewport};
    let mut doc = styled(
        "<body><p id=a>x</p></body>",
        "p{color:rgb(1,1,1)}@media (min-resolution: 2dppx){p{color:rgb(9,9,9)}}",
    );
    assert_eq!(color(&doc, "a"), "rgb(1, 1, 1)");
    let viewport =
        Viewport::new(Px(800.0), Px(600.0), Scale::new(2.0).expect("scale")).expect("viewport");
    doc.set_media(MediaFeatures {
        viewport,
        ..MediaFeatures::default()
    })
    .expect("media");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(color(&doc, "a"), "rgb(9, 9, 9)");
}

const HAS_CSS: &str = "div{height:10px}div:has(> .x){height:50px}";

#[test]
fn has_selector_resizes_only_the_parent_that_has_the_child() {
    let doc = styled(
        "<body><div id=a><div class=x></div></div><div id=b><div></div></div></body>",
        HAS_CSS,
    );
    let height = |id| doc.rect_of(by_id(&doc, id)).expect("box").size.height.0;
    assert_eq!((height("a"), height("b")), (50.0, 10.0));
}

#[test]
fn has_selector_restyles_when_the_class_is_added_and_removed_later() {
    let mut doc = styled("<body><div id=a><div id=i></div></div></body>", HAS_CSS);
    let (a, i) = (by_id(&doc, "a"), by_id(&doc, "i"));
    let height = |doc: &crate::adapters::secondary::engine::EngineDocument| {
        doc.rect_of(a).expect("box").size.height.0
    };
    assert_eq!(height(&doc), 10.0);
    doc.add_class(i, "x").expect("adds");
    doc.resolve(0.1).expect("resolve");
    assert_eq!(height(&doc), 50.0);
    doc.remove_class(i, "x").expect("removes");
    doc.resolve(0.2).expect("resolve");
    assert_eq!(height(&doc), 10.0);
}

#[test]
fn supports_selector_has_is_true_because_the_engine_matches_it() {
    let doc = styled("<p>", "");
    assert!(doc.supports("selector(:has(*))"));
    assert!(doc.supports("selector(:has(> .x))"));
}
