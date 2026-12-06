//! Animations of registered custom properties, and per-child stagger with `sibling-index()`.

use super::support::{by_id, rect, styled};

#[test]
fn animation_a_registered_property_interpolates_and_its_dependants_follow() {
    // An integer `--chars` animated in steps of characters, consumed by `calc()` in a width; a
    // `<number>` `--k` (consumed as a length) animated smoothly.
    let mut doc = styled(
        "<div id=t></div><div id=u></div>",
        "@property --chars{syntax:'<integer>';inherits:false;initial-value:0}\
         @property --k{syntax:'<number>';inherits:false;initial-value:0}\
         @keyframes type{from{--chars:0}to{--chars:10}}\
         @keyframes grow{from{--k:0}to{--k:100}}\
         div{height:5px}\
         #t{width:calc(var(--chars) * 10px);animation:type 1s linear both}\
         #u{width:calc(var(--k) * 1px);animation:grow 1s linear both}",
    );
    doc.resolve(0.0).expect("resolve");
    doc.resolve(0.5).expect("resolve");
    assert_eq!(rect(&doc, "t").size.width.0, 50.0, "five characters");
    assert_eq!(rect(&doc, "u").size.width.0, 50.0);
    doc.resolve(0.74).expect("resolve");
    assert_eq!(rect(&doc, "t").size.width.0, 70.0, "an integer rounds");
    assert!((rect(&doc, "u").size.width.0 - 74.0).abs() < 0.01);
}

#[test]
fn animation_sibling_index_staggers_transition_delays() {
    let mut doc = styled(
        "<ul><li id=a></li><li id=b></li><li id=c></li></ul>",
        "li{display:block;height:5px;opacity:0;\
           transition:opacity 1s linear calc(sibling-index() * 100ms)}\
         ul.on li{opacity:1}",
    );
    let ul = doc.query_selector("ul").expect("parses").expect("found");
    doc.resolve(0.0).expect("resolve");
    doc.add_class(ul, "on").expect("adds");
    doc.resolve(0.0).expect("resolve");
    doc.resolve(0.6).expect("resolve");
    let opacity = |id: &str| -> f32 {
        doc.computed_style(by_id(&doc, id), "opacity")
            .expect("styled")
            .parse()
            .expect("a number")
    };
    // Delays of 100, 200 and 300ms: half, four tenths and three tenths of the way at 0.6s.
    assert!((opacity("a") - 0.5).abs() < 1e-6, "{}", opacity("a"));
    assert!((opacity("b") - 0.4).abs() < 1e-6, "{}", opacity("b"));
    assert!((opacity("c") - 0.3).abs() < 1e-6, "{}", opacity("c"));
}
