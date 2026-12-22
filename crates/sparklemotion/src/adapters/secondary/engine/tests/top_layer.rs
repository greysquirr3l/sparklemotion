//! Popovers, modal dialogs and anchor positioning in the engine.

use super::support::{by_id, page, rect, xywh};
use crate::adapters::secondary::engine::EngineDocument;

/// The split button of the CSS guides: a menu anchored under the button group, and a chevron
/// that turns while the menu is open.
const SPLIT: &str = "<style>
html, body { margin: 0; padding: 8px }
.split { display: inline-flex; gap: 2px; anchor-name: --split }
.split button { height: 40px; padding: 0 20px; border: 0 }
.split:has(+ :popover-open) .chev { rotate: 180deg }
.menu { position-anchor: --split; inset: auto; top: anchor(bottom); left: anchor(left);
        min-width: anchor-size(width); margin: 4px 0 0; padding: 6px; border: none }
</style>
<div class=split id=split><button id=save>Save</button><button id=chev class=chev popovertarget=m>v</button></div>
<div id=m popover class=menu><button id=draft>Save as draft</button></div>
<p id=outside>outside</p>";

fn open(doc: &EngineDocument) -> bool {
    doc.is_popover_open(by_id(doc, "m"))
}

fn rotation(doc: &EngineDocument) -> Option<f32> {
    doc.transform_of(by_id(doc, "chev"))
        .expect("styled")
        .map(|m| m.b.atan2(m.a).to_degrees())
}

#[test]
fn window_popover_opens_at_its_anchor_and_turns_the_chevron() {
    let mut doc = page(SPLIT);
    assert!(!open(&doc));
    assert_eq!(
        rect(&doc, "m").size.width.0,
        0.0,
        "a closed popover is not shown"
    );
    let chev = by_id(&doc, "chev");
    assert!(doc.press_for_popovers(Some(chev)).expect("presses"));
    doc.resolve(0.0).expect("resolves");
    assert!(open(&doc));
    let split = rect(&doc, "split");
    let (x, y, width, _) = xywh(rect(&doc, "m"));
    assert_eq!(x, split.origin.x.0, "left edges line up");
    assert_eq!(
        y,
        split.bottom().0 + 4.0,
        "under the group, after its margin"
    );
    assert!(width >= split.size.width.0, "at least the group's width");
    let turned = rotation(&doc).expect("turned");
    assert!((turned.abs() - 180.0).abs() < 0.01, "{turned}");
    assert_eq!(doc.top_layer(), [by_id(&doc, "m")]);
}

#[test]
fn window_popover_closes_on_a_press_outside_the_trigger_again_or_escape() {
    let mut doc = page(SPLIT);
    let (chev, draft, outside) = (
        by_id(&doc, "chev"),
        by_id(&doc, "draft"),
        by_id(&doc, "outside"),
    );
    doc.press_for_popovers(Some(chev)).expect("opens");
    assert!(
        !doc.press_for_popovers(Some(draft)).expect("inside"),
        "a press inside keeps it"
    );
    assert!(open(&doc));
    doc.press_for_popovers(Some(outside)).expect("outside");
    assert!(!open(&doc));
    doc.press_for_popovers(Some(chev)).expect("opens");
    doc.press_for_popovers(Some(chev)).expect("toggles");
    assert!(!open(&doc), "the trigger toggles it");
    doc.press_for_popovers(Some(chev)).expect("opens");
    assert!(doc.dismiss_top().expect("escape"));
    assert!(!open(&doc));
    doc.resolve(0.0).expect("resolves");
    assert_eq!(rotation(&doc), None, "the chevron turns back");
    // What anchoring wrote is gone with it.
    let m = by_id(&doc, "m");
    assert_eq!(
        doc.attribute(m, "style")
            .expect("reads")
            .unwrap_or_default(),
        ""
    );
}

#[test]
fn window_a_modal_dialog_has_a_backdrop_and_closes_on_escape() {
    let mut doc = page(
        "<style>dialog::backdrop { background: rgb(255, 0, 0) } dialog:open { color: rgb(0, 128, 0) }</style>\
         <dialog id=d><p>Sure?</p></dialog><main id=main>page</main>",
    );
    let dialog = by_id(&doc, "d");
    doc.show_modal(dialog).expect("opens");
    doc.resolve(0.0).expect("resolves");
    let layer = doc.top_layer();
    assert_eq!(layer.len(), 2, "backdrop, then dialog");
    assert_eq!(layer.last(), Some(&dialog));
    let backdrop = layer.first().copied().expect("backdrop");
    assert_eq!(
        doc.computed_style(backdrop, "background-color")
            .expect("styled"),
        "rgb(255, 0, 0)"
    );
    assert_eq!(
        doc.computed_style(dialog, "color").expect("styled"),
        "rgb(0, 128, 0)"
    );
    assert!(doc.dismiss_top().expect("escape"));
    doc.resolve(0.0).expect("resolves");
    assert_eq!(doc.top_layer(), Vec::new());
    assert_eq!(doc.attribute(dialog, "open").expect("reads"), None);
    assert!(
        doc.show_modal(by_id(&doc, "main")).is_err(),
        "only a <dialog>"
    );
}

#[test]
fn window_a_modal_dialog_takes_its_hits_and_its_backdrop_blocks_the_page() {
    use crate::domain::geometry::{Point, Px};
    let mut doc = page(
        "<style>body { margin: 0 } main { height: 100vh } dialog { width: 200px; height: 120px }</style>\
         <main id=main>page</main><dialog id=d><p id=inside>Sure?</p></dialog>",
    );
    let dialog = by_id(&doc, "d");
    let main = by_id(&doc, "main");
    doc.show_modal(dialog).expect("opens");
    doc.resolve(0.0).expect("resolves");
    let layer = doc.top_layer();
    assert_eq!(layer.len(), 2, "backdrop, then dialog");
    let backdrop = layer.first().copied().expect("backdrop");
    assert_eq!(layer.last(), Some(&dialog));

    let inside = rect(&doc, "inside");
    let point = Point::new(
        Px(inside.origin.x.0 + inside.size.width.0 / 2.0),
        Px(inside.origin.y.0 + inside.size.height.0 / 2.0),
    );
    let hit = doc.node_at_point(point).expect("hits").expect("a node");
    let mut current = Some(hit);
    let mut in_dialog = false;
    while let Some(node) = current {
        if node == dialog {
            in_dialog = true;
            break;
        }
        current = doc.parent_element(node);
    }
    assert!(
        in_dialog,
        "a point inside the dialog hits it or a descendant, got {hit:?}"
    );

    let hit = doc
        .node_at_point(Point::new(Px(4.0), Px(4.0)))
        .expect("hits")
        .expect("a node");
    assert_eq!(
        hit, backdrop,
        "outside the dialog the backdrop takes the hit"
    );
    assert_ne!(hit, main, "the page underneath stays blocked");
}

#[test]
fn window_the_top_layer_paints_after_everything_else() {
    use crate::domain::item::DisplayItem;
    let mut doc = page(
        "<style>#m { background: rgb(0, 0, 255) } #late { position: relative; z-index: 10;
         background: rgb(255, 0, 0); height: 20px }</style>\
         <div id=m popover>menu</div><div id=late>later</div>",
    );
    let m = by_id(&doc, "m");
    doc.show_popover(m, None).expect("opens");
    doc.resolve(0.0).expect("resolves");
    let build = doc.build_display_list().expect("builds");
    let last_fill = build.list.items().iter().rev().find_map(|item| match item {
        DisplayItem::Fill(fill) => Some(fill.node),
        _ => None,
    });
    assert_eq!(last_fill, Some(m), "the popover's background paints last");
}

#[test]
fn window_popover_restyles_its_neighbours_when_it_closes_after_a_layout() {
    let mut doc = page(SPLIT);
    let (chev, outside) = (by_id(&doc, "chev"), by_id(&doc, "outside"));
    doc.press_for_popovers(Some(chev)).expect("opens");
    doc.resolve(0.0).expect("resolves");
    assert!(rotation(&doc).is_some(), "turned while open");
    doc.press_for_popovers(Some(outside)).expect("closes");
    doc.resolve(0.0).expect("resolves");
    assert_eq!(rotation(&doc), None, "the chevron turns back");
}
