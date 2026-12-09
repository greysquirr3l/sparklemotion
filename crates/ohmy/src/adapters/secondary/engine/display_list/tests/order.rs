//! Painting order and stacking contexts (CSS 2.1 Appendix E).

use super::support::built;
use crate::domain::geometry::{Point, Px};
use crate::domain::item::DisplayItem;
use crate::domain::spatial::SpatialId;

const RESET: &str = "html,body{margin:0}div{height:10px;width:10px}";

fn css(extra: &str) -> String {
    format!("{RESET}{extra}")
}

#[test]
fn appendix_e_order_within_one_context() {
    let page = built(
        "<body><div id=root>\
           <div id=pos1></div><div id=auto></div><div id=pos0></div>\
           <div id=float></div><div id=flow></div><div id=neg></div></div></body>",
        &css(
            "#root{position:relative;z-index:0;background:#000;height:100px}\
              div div{background:red}\
              #neg{position:absolute;z-index:-1}\
              #flow{}\
              #float{float:left}\
              #pos0{position:absolute;z-index:0}\
              #auto{position:relative}\
              #pos1{position:absolute;z-index:1}",
        ),
    );
    let names = ["root", "neg", "flow", "float", "pos0", "auto", "pos1"];
    let fills: Vec<String> = built_fills(&page, &names);
    assert_eq!(
        fills,
        [
            "root", "neg", "flow", "float", // root, negative, in-flow, float
            "auto", "pos0", // positioned z-index auto and 0, in tree order
            "pos1", // positive
        ]
    );
}

#[test]
fn positioned_boxes_paint_in_tree_order_through_ordinary_blocks() {
    // A blob behind a glass panel: Blitz lists the absolute blob with the root, after `body`,
    // and the relative panel inside `body`, so the blob painted on top of the panel. CSS paints
    // both in step 8 of the root context, in tree order.
    let page = built(
        "<body><div id=blob></div><div id=panel></div></body>",
        &css("#blob{position:absolute;background:red}\
              #panel{position:relative;background:blue}"),
    );
    assert_eq!(built_fills(&page, &["blob", "panel"]), ["blob", "panel"]);

    // Deeper: an ordinary wrapper holds a relative box and an opacity group, and an absolute
    // box comes before the wrapper. All three paint after the in-flow block, in tree order.
    let page = built(
        "<body><div id=abs></div><div id=wrap><div id=rel></div><div id=flow></div>\
         <div id=faded></div></div></body>",
        &css("#abs{position:absolute;background:red}\
              #wrap{background:#eee;height:50px}\
              #rel{position:relative;background:blue}\
              #flow{background:green}\
              #faded{opacity:.5;background:gray}"),
    );
    assert_eq!(
        built_fills(&page, &["abs", "wrap", "rel", "flow", "faded"]),
        ["wrap", "flow", "abs", "rel", "faded"]
    );
}

fn built_fills(page: &super::support::Built, names: &[&str]) -> Vec<String> {
    page.tags(names)
        .into_iter()
        .filter_map(|t| t.strip_prefix("fill:").map(str::to_owned))
        .collect()
}

#[test]
fn z_index_sorts_siblings_inside_a_context() {
    let page = built(
        "<body><div id=a></div><div id=b></div><div id=c></div></body>",
        &css("div{position:absolute;background:red}\
              #a{z-index:3}#b{z-index:1}#c{z-index:2}"),
    );
    assert_eq!(built_fills(&page, &["a", "b", "c"]), ["b", "c", "a"]);
}

#[test]
fn positioned_content_paints_over_in_flow_content_even_when_earlier() {
    let page = built(
        "<body><div id=p></div><div id=n></div></body>",
        &css("div{background:red}#p{position:relative;margin-bottom:-10px}"),
    );
    assert_eq!(built_fills(&page, &["p", "n"]), ["n", "p"]);
}

#[test]
fn opacity_wraps_the_subtree_in_a_context() {
    let page = built(
        "<body><div id=a><div id=b></div></div></body>",
        &css("div{background:red}#a{opacity:.5;height:20px}"),
    );
    assert_eq!(
        page.tags(&["a", "b"]),
        ["push-sc:a", "fill:a", "fill:b", "pop-sc:a"]
    );
}

#[test]
fn nested_contexts_are_balanced_and_ordered() {
    let page = built(
        "<body><div id=a><div id=b><div id=c></div></div></div></body>",
        &css("div{background:red;height:30px}\
              #a{opacity:.9}#b{transform:translate(5px,5px)}#c{filter:blur(1px)}"),
    );
    assert_eq!(
        page.tags(&["a", "b", "c"]),
        [
            "push-sc:a",
            "fill:a",
            "push-sc:b",
            "fill:b",
            "push-sc:c",
            "fill:c",
            "pop-sc:c",
            "pop-sc:b",
            "pop-sc:a"
        ]
    );
}

#[test]
fn every_context_trigger_makes_one_and_plain_boxes_make_none() {
    let triggers = [
        "opacity:.5",
        "transform:rotate(3deg)",
        "filter:blur(2px)",
        "backdrop-filter:blur(2px)",
        "mix-blend-mode:multiply",
        "isolation:isolate",
        "clip-path:circle(40%)",
        "will-change:transform",
        "contain:paint",
        "position:relative;z-index:1",
        "position:fixed",
        "position:sticky",
    ];
    for style in triggers {
        let page = built(
            "<body><div id=a></div></body>",
            &css(&format!("#a{{background:red;{style}}}")),
        );
        let pushes = page
            .tags(&["a"])
            .iter()
            .filter(|t| t.starts_with("push-sc"))
            .count();
        assert_eq!(pushes, 1, "{style}");
    }
    for style in [
        "position:relative",
        "position:absolute",
        "z-index:5",
        "overflow:hidden",
        "opacity:1",
    ] {
        let page = built(
            "<body><div id=a></div></body>",
            &css(&format!("#a{{background:red;{style}}}")),
        );
        let pushes = page
            .tags(&["a"])
            .iter()
            .filter(|t| t.starts_with("push-sc"))
            .count();
        assert_eq!(pushes, 0, "{style}");
    }
}

#[test]
fn a_positive_context_escapes_a_plain_ancestor_but_not_a_context() {
    let page = built(
        "<body><div id=wrap><div id=hi></div></div><div id=after></div></body>",
        &css("div{background:red}\
              #hi{position:absolute;z-index:5}\
              #wrap{height:20px}"),
    );
    // `hi` hoists to the root context: it paints after `after`, though it sits inside `wrap`.
    assert_eq!(
        built_fills(&page, &["wrap", "hi", "after"]),
        ["wrap", "after", "hi"]
    );
    let page = built(
        "<body><div id=wrap><div id=hi></div></div><div id=after></div></body>",
        &css("div{background:red}\
              #hi{position:absolute;z-index:5}\
              #wrap{height:20px;opacity:.9}"),
    );
    // CSS keeps `hi` inside `wrap`'s group, because `wrap` is a context. Blitz lists it with the
    // root, its containing block; the builder moves it back into the group. The group paints in
    // step 8 (an opacity below 1 paints as if positioned at `z-index: 0`), after the in-flow
    // `after`; headless Chrome draws an overlap of the two that way.
    assert_eq!(
        page.tags(&["wrap", "hi", "after"]),
        [
            "fill:after",
            "push-sc:wrap",
            "fill:wrap",
            "push-sc:hi",
            "fill:hi",
            "pop-sc:hi",
            "pop-sc:wrap",
        ]
    );
}

#[test]
fn display_none_and_visibility_hidden_paint_nothing_of_their_own() {
    let page = built(
        "<body><div id=gone></div><div id=ghost><div id=kid></div></div></body>",
        &css(
            "div{background:red}#gone{display:none}#ghost{visibility:hidden}#kid{visibility:visible}",
        ),
    );
    assert_eq!(built_fills(&page, &["gone", "ghost", "kid"]), ["kid"]);
}

#[test]
fn a_static_flex_item_with_a_z_index_is_a_stacking_context() {
    // `#neg` has a negative z-index inside `#item`. It can only paint above the item's own
    // background if the item is a context of its own; without that, `#neg` would be sorted
    // into the root context and paint below `#item`.
    let page = built(
        "<body><div id=flex><div id=item><div id=neg></div></div></div></body>",
        &css("#flex{display:flex}\
             #item{z-index:1;background:red}\
             #neg{position:relative;z-index:-1;background:blue}"),
    );
    let tags = page.tags(&["item", "neg"]);
    assert_eq!(
        tags,
        [
            "push-sc:item",
            "fill:item",
            "push-sc:neg",
            "fill:neg",
            "pop-sc:neg",
            "pop-sc:item"
        ],
        "{tags:?}"
    );
}

#[test]
fn a_static_grid_item_with_a_z_index_is_a_stacking_context() {
    let page = built(
        "<body><div id=grid><div id=item></div></div></body>",
        &css("#grid{display:grid}#item{z-index:2;background:red}"),
    );
    assert_eq!(
        page.tags(&["item"]),
        ["push-sc:item", "fill:item", "pop-sc:item"]
    );
}

#[test]
fn floats_paint_after_the_inline_text_of_their_block() {
    // CSS 2.1 Appendix E paints floats before the inline content of the same block. Blitz lists
    // the floats after it, and the builder keeps Blitz's order; the difference shows only when a
    // float and text overlap (a negative margin). This test pins the current order.
    let page = built(
        "<body><p id=p>text<span id=f style='float:left;width:10px;height:10px;background:red'></span></p></body>",
        &css("p{margin:0}"),
    );
    let tags = page.tags(&["p", "f"]);
    let text = tags.iter().position(|t| t.starts_with("text:"));
    let float = tags.iter().position(|t| t == "fill:f");
    assert!(text.is_some() && float.is_some(), "{tags:?}");
    assert!(text < float, "{tags:?}");
}

#[test]
fn fixed_and_absolute_boxes_paint_inside_an_opacity_ancestor() {
    let page = built(
        "<body><div id=wrap><div id=fixed></div><div id=tip></div></div><div id=after></div></body>",
        &css("div{background:red}\
              #wrap{opacity:.5;height:20px}\
              #fixed{position:fixed;top:50px;left:50px}\
              #tip{position:absolute;top:80px;left:80px}"),
    );
    // The opacity group paints in step 8, after the in-flow `after`, with both boxes inside it.
    assert_eq!(
        page.tags(&["wrap", "fixed", "tip", "after"]),
        [
            "fill:after",
            "push-sc:wrap",
            "fill:wrap",
            "push-sc:fixed",
            "fill:fixed",
            "pop-sc:fixed",
            "fill:tip",
            "pop-sc:wrap",
        ]
    );
    let group = page
        .build
        .list
        .items()
        .iter()
        .find_map(|i| match i {
            DisplayItem::PushStackingContext(g) if g.node == page.node("wrap") => Some(g),
            _ => None,
        })
        .expect("the wrapper's group");
    assert!((group.opacity.get() - 0.5).abs() < f32::EPSILON);
    // The fixed box sits on the viewport, the tooltip on the document's scroll frame.
    let place = |name: &str| {
        let index = page
            .placed
            .items()
            .iter()
            .position(|i| matches!(i, DisplayItem::Fill(_)) && i.node() == page.node(name))
            .expect("painted");
        page.placed.places()[index].spatial
    };
    assert_eq!(place("fixed"), SpatialId::ROOT);
    assert_ne!(place("tip"), SpatialId::ROOT);
}

#[test]
fn a_blend_mode_keeps_its_z_indexed_descendants_in_its_group() {
    // Blitz does not treat a blend mode as a context and sorts `#hi` into the root context.
    let page = built(
        "<body><div id=blend><div id=hi></div></div><div id=after></div></body>",
        &css("div{background:red}\
              #blend{mix-blend-mode:multiply;height:20px}\
              #hi{position:relative;z-index:2}"),
    );
    let tags = page.tags(&["blend", "hi", "after"]);
    let close = tags.iter().position(|t| t == "pop-sc:blend");
    let hi = tags.iter().position(|t| t == "fill:hi");
    assert!(hi < close, "{tags:?}");
}

#[test]
fn scrolling_a_container_changes_its_scroll_frame_and_no_item() {
    let mut page = built(
        "<body><div id=s><div id=a></div><div id=b></div></div></body>",
        &css("#s{height:50px;width:50px;overflow:auto}\
              #a,#b{height:100px;background:red}#b{background:blue}"),
    );
    let before = page.placed.clone();
    let s = page.node("s");
    let at = page
        .doc
        .scroll_to(s, Point::new(Px(0.0), Px(70.0)))
        .expect("scrolls");
    assert_eq!(at.y, Px(70.0));
    let after = page.doc.build_display_list().expect("builds").list;
    assert_eq!(after.items(), before.items());
    assert_eq!(after.places(), before.places());
    assert_eq!(after.clips(), before.clips());
    let frame = after.scroll_frame(s).expect("a scroll frame");
    let changed: Vec<usize> = (0..after.spatial().len())
        .filter(|&i| after.spatial()[i] != before.spatial()[i])
        .collect();
    assert_eq!(changed, [frame.0 as usize]);
    // Resolved, the content moved up by the offset.
    let flat = after.resolved();
    let b = flat
        .items()
        .iter()
        .find_map(|i| match i {
            DisplayItem::Fill(f) if f.node == page.node("b") => Some(f.shape.rect.origin.y.0),
            _ => None,
        })
        .expect("b paints");
    assert_eq!(b, 100.0 - 70.0);
    page.doc
        .scroll_to(s, Point::default())
        .expect("scrolls back");
}

#[test]
fn a_sticky_header_stays_at_the_top_of_its_scrollport() {
    let mut page = built(
        "<body><div id=s><div id=head></div><div id=body></div></div></body>",
        &css("#s{height:50px;width:50px;overflow:auto}\
              #head{position:sticky;top:0;height:10px;background:red}\
              #body{height:200px;background:blue}"),
    );
    let s = page.node("s");
    page.doc
        .scroll_to(s, Point::new(Px(0.0), Px(80.0)))
        .expect("scrolls");
    let list = page.doc.build_display_list().expect("builds").list;
    let flat = list.resolved();
    let top = flat
        .items()
        .iter()
        .find_map(|i| match i {
            DisplayItem::Fill(f) if f.node == page.node("head") => Some(f.shape.rect.origin.y.0),
            _ => None,
        })
        .expect("the header paints");
    assert_eq!(
        top, 0.0,
        "the header holds `top: 0` while its container scrolls"
    );
}
