//! Box rectangles for the layout modes the engine supports.

use super::support::{by_id, page, rect, styled, xywh};
use crate::adapters::secondary::engine::{EngineDocument, EngineOptions};
use crate::domain::viewport::MediaFeatures;

const RESET: &str = "html,body{margin:0;padding:0}";

fn css(extra: &str) -> String {
    format!("{RESET}{extra}")
}

#[test]
fn html_and_body_fill_the_viewport_width() {
    let doc = page("<body><p id=p>x</p></body>");
    let root = doc.root().expect("root");
    assert_eq!(doc.rect_of(root).expect("box").size.width.0, 800.0);
}

#[test]
fn block_children_stack_and_take_the_container_width() {
    let doc = styled(
        "<body><div id=a></div><div id=b></div></body>",
        &css("#a{height:30px}#b{height:20px;margin-top:5px}"),
    );
    assert_eq!(xywh(rect(&doc, "a")), (0.0, 0.0, 800.0, 30.0));
    assert_eq!(xywh(rect(&doc, "b")), (0.0, 35.0, 800.0, 20.0));
}

#[test]
fn flexbox_distributes_space_by_grow_factor() {
    let doc = styled(
        "<body><div id=row><div id=a></div><div id=b></div><div id=c></div></div></body>",
        &css("#row{display:flex;width:300px;height:40px}\
             #a{width:60px}#b{flex:1}#c{flex:2}"),
    );
    assert_eq!(xywh(rect(&doc, "a")), (0.0, 0.0, 60.0, 40.0));
    let (bx, _, bw, _) = xywh(rect(&doc, "b"));
    let (cx, _, cw, _) = xywh(rect(&doc, "c"));
    assert_eq!((bx, cx), (60.0, 60.0 + bw));
    assert!((cw / bw - 2.0).abs() < 0.01 && (bw + cw - 240.0).abs() < 0.5);
}

#[test]
fn grid_places_items_in_tracks() {
    let doc = styled(
        "<body><div id=g><div id=a></div><div id=b></div><div id=c></div></div></body>",
        &css(
            "#g{display:grid;grid-template-columns:100px 1fr;grid-auto-rows:20px;\
             column-gap:10px;width:310px}",
        ),
    );
    assert_eq!(xywh(rect(&doc, "a")), (0.0, 0.0, 100.0, 20.0));
    assert_eq!(xywh(rect(&doc, "b")), (110.0, 0.0, 200.0, 20.0));
    assert_eq!(xywh(rect(&doc, "c")), (0.0, 20.0, 100.0, 20.0));
}

#[test]
fn inline_text_wraps_when_the_container_is_narrow() {
    let text = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu";
    let html = format!("<body><p id=wide>{text}</p><p id=narrow>{text}</p></body>");
    let doc = styled(
        &html,
        &css("p{margin:0;font-size:16px}#wide{width:2000px}#narrow{width:80px}"),
    );
    let wide = rect(&doc, "wide").size.height.0;
    let narrow = rect(&doc, "narrow").size.height.0;
    assert!(wide > 0.0, "text has height");
    assert!(
        narrow >= 3.0 * wide,
        "wrapped to several lines: {narrow} vs {wide}"
    );
}

#[test]
fn floats_sit_side_by_side_and_leave_flow() {
    let doc = styled(
        "<body><div id=a></div><div id=b></div><div id=after></div></body>",
        &css(
            "#a{float:left;width:100px;height:50px}#b{float:left;width:60px;height:30px}\
             #after{height:10px;clear:both}",
        ),
    );
    assert_eq!(xywh(rect(&doc, "a")), (0.0, 0.0, 100.0, 50.0));
    assert_eq!(xywh(rect(&doc, "b")), (100.0, 0.0, 60.0, 30.0));
    assert_eq!(
        xywh(rect(&doc, "after")).1,
        50.0,
        "clear moves below the tallest float"
    );
}

#[test]
fn absolute_positioning_uses_the_nearest_positioned_ancestor() {
    let doc = styled(
        "<body><div id=box><div id=pin></div></div></body>",
        &css(
            "#box{position:relative;margin-left:40px;margin-top:10px;width:200px;height:100px}\
             #pin{position:absolute;right:5px;bottom:7px;width:30px;height:20px}",
        ),
    );
    assert_eq!(xywh(rect(&doc, "box")), (40.0, 10.0, 200.0, 100.0));
    assert_eq!(
        xywh(rect(&doc, "pin")),
        (
            40.0 + 200.0 - 5.0 - 30.0,
            10.0 + 100.0 - 7.0 - 20.0,
            30.0,
            20.0
        )
    );
}

#[test]
fn viewport_and_scale_reach_media_queries_and_units() {
    let mut doc = styled(
        "<body><div id=a></div></body>",
        &css("#a{width:50vw;height:10px}@media (max-width:500px){#a{height:99px}}"),
    );
    assert_eq!(xywh(rect(&doc, "a")), (0.0, 0.0, 400.0, 10.0));
    let media = MediaFeatures {
        viewport: crate::domain::viewport::Viewport::new(
            crate::domain::geometry::Px(400.0),
            crate::domain::geometry::Px(300.0),
            crate::domain::geometry::Scale::new(2.0).expect("scale"),
        )
        .expect("viewport"),
        ..MediaFeatures::default()
    };
    doc.set_media(media).expect("media");
    doc.resolve(0.0).expect("resolve");
    // CSS pixels do not change with the device pixel ratio, only the viewport size does.
    assert_eq!(xywh(rect(&doc, "a")), (0.0, 0.0, 200.0, 99.0));
    assert_eq!(doc.media(), media);
}

#[test]
fn layout_snapshot_lists_every_element_box_in_document_order() {
    let doc = styled("<body><div id=a></div></body>", &css("#a{height:12px}"));
    let snap = doc.layout_snapshot().expect("snapshot");
    let a = by_id(&doc, "a");
    assert_eq!(snap.rect_of(a).map(|r| r.size.height.0), Some(12.0));
    assert_eq!(snap.boxes().first().map(|b| Some(b.node)), Some(doc.root()));
}

#[test]
fn node_at_point_finds_the_topmost_element_in_css_pixels() {
    use crate::domain::geometry::{Point, Px};
    let doc = styled(
        "<body><div id=a></div><div id=b></div></body>",
        &css("#a{height:30px}#b{height:30px}"),
    );
    let at = |x, y| doc.node_at_point(Point::new(Px(x), Px(y)));
    assert_eq!(at(10.0, 10.0), Ok(Some(by_id(&doc, "a"))));
    assert_eq!(at(10.0, 40.0), Ok(Some(by_id(&doc, "b"))));
    assert_eq!(at(-1.0, 10.0), Ok(None));
    assert_eq!(at(10.0, 700.0), Ok(None));
}

#[test]
fn the_one_pass_snapshot_matches_rect_of_for_every_element() {
    let mut doc = EngineDocument::from_html(
        "<body style='margin:8px'><p style='width:200px'>plain <b>bold <i>both</i> bold</b> \
         <a href=x>link</a> text that wraps over a few lines <span style='padding:3px'>padded</span> \
         <span></span><img width=10 height=10 style='vertical-align:top'> tail</p>\
         <div style='display:flex'><span>one</span><span>two</span></div></body>",
        EngineOptions::default(),
    )
    .expect("parses");
    doc.resolve(0.0).expect("resolves");
    let snapshot = doc.layout_snapshot().expect("snapshot");
    assert!(snapshot.boxes().len() > 8);
    for entry in snapshot.boxes() {
        let direct = doc.rect_of(entry.node).expect("rect");
        let close = |a: f32, b: f32| (a - b).abs() <= 1.0 / 32.0;
        assert!(
            close(entry.rect.origin.x.0, direct.origin.x.0)
                && close(entry.rect.origin.y.0, direct.origin.y.0)
                && close(entry.rect.size.width.0, direct.size.width.0)
                && close(entry.rect.size.height.0, direct.size.height.0),
            "{:?}: snapshot {:?}, rect_of {:?}",
            entry.node,
            entry.rect,
            direct
        );
    }
}

#[test]
fn the_snapshot_of_a_paragraph_of_many_spans_is_fast() {
    // Asking Blitz for the box of each span walks the whole paragraph each time: 20 000 spans
    // took 7 seconds in a release build. One pass over the paragraph keeps this near the cost of
    // the layout itself. The time bound below is a hang guard, not a performance claim: it is
    // far above the cost in a debug build, so a loaded machine cannot trip it.
    let html = format!(
        "<div style='width:300px'>{}</div>",
        "<span>word</span> ".repeat(8_000)
    );
    let limits = crate::adapters::secondary::engine::Limits::unlimited();
    let mut doc = EngineDocument::from_html(&html, EngineOptions::default().with_limits(limits))
        .expect("parses");
    doc.resolve(0.0).expect("resolves");
    let started = std::time::Instant::now();
    let snapshot = doc.layout_snapshot().expect("snapshot");
    assert!(snapshot.boxes().len() > 8_000);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(60),
        "hang guard: {:?}",
        started.elapsed()
    );
}

/// The document scroller's content size, from a fresh display list.
fn scroll_content(doc: &EngineDocument) -> (f32, f32) {
    use crate::domain::spatial::SpatialKind;
    let build = doc.build_display_list().expect("builds");
    build
        .list
        .spatial()
        .iter()
        .find_map(|node| match node.kind {
            SpatialKind::Scroll {
                content_size,
                scrollport: _,
                offset: _,
            } => Some((content_size.width.0, content_size.height.0)),
            _ => None,
        })
        .expect("the document scroller")
}

#[test]
fn a_scale_change_alone_keeps_a_short_document_unscrollable() {
    use crate::domain::geometry::{Px, Scale};
    use crate::domain::viewport::Viewport;
    let at = |scale: f32| MediaFeatures {
        viewport: Viewport::new(Px(400.0), Px(300.0), Scale::new(scale).expect("a scale"))
            .expect("a viewport"),
        ..MediaFeatures::default()
    };
    // A standards-mode document: the quirks-mode rules would make the document as tall as
    // the viewport, and this is about the scale change rather than the mode.
    let mut doc = styled(
        "<!doctype html><body><div id=a></div></body>",
        &css("#a{height:50px}"),
    );
    doc.set_media(at(2.0)).expect("media");
    doc.resolve(0.0).expect("resolves");
    assert_eq!(scroll_content(&doc), (400.0, 50.0), "at scale 2");
    // Moving the window to a scale 1 display changes no CSS length, but Blitz keeps the
    // scrollable overflow in device pixels.
    doc.set_media(at(1.0)).expect("media");
    doc.resolve(0.0).expect("resolves");
    assert_eq!(scroll_content(&doc), (400.0, 50.0), "at scale 1");
    doc.set_media(at(2.0)).expect("media");
    doc.resolve(0.0).expect("resolves");
    assert_eq!(scroll_content(&doc), (400.0, 50.0), "back at scale 2");
}

#[test]
fn a_scale_change_alone_keeps_transforms_in_css_pixels() {
    use crate::domain::geometry::{Px, Scale};
    use crate::domain::viewport::Viewport;
    let at = |scale: f32| MediaFeatures {
        viewport: Viewport::new(Px(400.0), Px(300.0), Scale::new(scale).expect("a scale"))
            .expect("a viewport"),
        ..MediaFeatures::default()
    };
    let mut doc = styled(
        "<body><div id=r></div></body>",
        &css("#r{width:20px;height:20px;transform:translateX(30px)}"),
    );
    let shift = |doc: &EngineDocument| {
        doc.transform_of(by_id(doc, "r"))
            .expect("styled")
            .map_or(0.0, |m| m.e)
    };
    for scale in [2.0, 1.0, 3.0] {
        doc.set_media(at(scale)).expect("media");
        doc.resolve(0.0).expect("resolves");
        assert!(
            (shift(&doc) - 30.0).abs() < 0.01,
            "at scale {scale}: {}",
            shift(&doc)
        );
        // Asked again before the next layout, as transitions ask what an element showed: the
        // answer may not lean on a copy made at the old scale. It once came out doubled.
        let next = if scale > 1.5 { 1.0 } else { 2.0 };
        doc.set_media(at(next)).expect("media");
        assert!(
            (shift(&doc) - 30.0).abs() < 0.01,
            "from scale {scale} to {next} before a resolve: {}",
            shift(&doc)
        );
    }
}
