//! The documents the benchmarks measure.
//!
//! Each fixture is a workload someone would actually open: a page with many nodes, a list that
//! restyles on hover, a strip that scrolls, a card that transforms, a panel that blurs, the
//! periodic table of the pattern lab, and the scroll-timeline lab. They are built once and
//! shared by every benchmark that measures the same shape, so two benchmarks compare the same
//! document rather than two documents that differ by an accident of their markup.
//!
//! Every function that can fail returns the error, because a benchmark that cannot build its
//! document must say so rather than panic in the middle of a measurement.

use sparklemotion::adapters::secondary::engine::{EngineDocument, EngineError, EngineOptions};
use sparklemotion::domain::element_state::ElementState;
use sparklemotion::domain::geometry::{Point, Px, Scale};
use sparklemotion::domain::ids::NodeId;
use sparklemotion::domain::viewport::{MediaFeatures, Viewport};

/// The width of the viewport every fixture is laid out in, in CSS pixels.
pub const VIEWPORT_WIDTH: f32 = 1280.0;
/// The height of the viewport every fixture is laid out in, in CSS pixels.
pub const VIEWPORT_HEIGHT: f32 = 800.0;

/// The media features every fixture is laid out against.
///
/// The viewport is a constant that is always valid, so the only way this can fail is a bug in
/// the constants; the default viewport is the fallback.
#[must_use]
pub fn media() -> MediaFeatures {
    let viewport = Viewport::new(Px(VIEWPORT_WIDTH), Px(VIEWPORT_HEIGHT), Scale::IDENTITY);
    MediaFeatures {
        viewport: viewport.unwrap_or_default(),
        ..MediaFeatures::default()
    }
}

/// Builds a document from `html` and `css`, laid out in the shared viewport.
///
/// # Errors
///
/// Returns the error the engine gives for HTML that does not parse, a stylesheet that does not
/// parse, or a resolve that fails.
pub fn document(html: &str, css: &str) -> Result<EngineDocument, EngineError> {
    let mut doc = EngineDocument::from_html(html, EngineOptions::default().with_media(media()))?;
    doc.add_stylesheet(css)?;
    doc.resolve(0.0)?;
    Ok(doc)
}

/// A page of `count` sections, each a heading and two paragraphs.
///
/// This is the shape of a long article: many boxes, many text runs, and a document tall enough
/// to scroll. The node count is what the initial-load benchmark names.
#[must_use]
pub fn article(count: usize) -> String {
    let mut parts = vec![String::from("<main><h1>Benchmark</h1>")];
    for index in 0..count {
        parts.push(format!(
            "<section id=section{index}><h2>Section {index}</h2>\
             <p>The first paragraph of section {index}, with some words in it that the \
             shaper has to lay out into glyphs before anything is drawn.</p>\
             <p>A second paragraph, so the section is two paragraphs deep and the line box \
             count goes up with it.</p></section>"
        ));
    }
    parts.push(String::from("</main>"));
    parts.join("")
}

/// The stylesheet for [`article`].
pub const ARTICLE_CSS: &str = "body{margin:0;font:16px sans-serif;color:#111}\
    main{max-width:760px;margin:0 auto;padding:24px}\
    h1{font-size:32px}section{padding:12px 0;border-bottom:1px solid #ddd}\
    h2{font-size:22px}p{line-height:1.5;margin:8px 0}";

/// A list of rows that restyle when the pointer is over them.
///
/// The hover benchmark measures a restyle of one row, which is what a table or a file list
/// does as the pointer moves over it.
#[must_use]
pub fn hover_list(count: usize) -> String {
    let mut parts = vec![String::from("<ul id=list>")];
    for index in 0..count {
        parts.push(format!(
            "<li id=row{index} class=row><span class=name>Item {index}</span>\
             <span class=meta>{}</span></li>",
            index * 128
        ));
    }
    parts.push(String::from("</ul>"));
    parts.join("")
}

/// The stylesheet for [`hover_list`].
pub const HOVER_LIST_CSS: &str = "body{margin:0;font:15px sans-serif}\
    #list{list-style:none;margin:0;padding:0}\
    .row{display:flex;justify-content:space-between;padding:6px 12px}\
    .row:hover{background:#dce8ff;color:#003}\
    .row:hover .name{font-weight:600}\
    .meta{color:#666}";

/// A tall page inside a box that scrolls vertically.
///
/// The scroll benchmark measures a scroll of this box: the offset moves and the list is
/// resolved again, but nothing is styled or laid out.
#[must_use]
pub fn scroll_page() -> String {
    let mut parts = vec![String::from("<div id=scroller><div id=content>")];
    for index in 0..400 {
        parts.push(format!(
            "<p id=line{index}>Line {index} of the scrolling content, long enough to wrap \
             onto a second line in a narrow column so the scroller has real content to \
             move through.</p>"
        ));
    }
    parts.push(String::from("</div></div>"));
    parts.join("")
}

/// The stylesheet for [`scroll_page`].
pub const SCROLL_PAGE_CSS: &str = "body{margin:0;font:14px sans-serif}\
    #scroller{height:600px;width:900px;overflow-y:auto;border:1px solid #ccc}\
    #content{padding:8px}#content p{margin:4px 0}";

/// A card that grows while its animation runs, over a panel that blurs what is behind it.
///
/// The transform benchmark measures the animation of the scale; the blur benchmark measures
/// the animation of a backdrop filter, which is the raster path.
#[must_use]
pub fn transform_and_blur() -> String {
    "<div id=stage><div id=glass class=glass></div>\
     <div id=card class=card>Card</div></div>"
        .to_string()
}

/// The stylesheet for [`transform_and_blur`].
pub const TRANSFORM_BLUR_CSS: &str = "body{margin:0;font:16px sans-serif}\
    #stage{position:relative;width:600px;height:400px;background:#eef}\
    .glass{position:absolute;inset:40px;backdrop-filter:blur(12px);background:#ffffff88;\
     border-radius:16px}\
    .card{position:absolute;left:120px;top:120px;width:200px;height:120px;background:#39c;\
     color:#fff;border-radius:12px;display:grid;place-items:center;\
     animation:grow linear infinite alternate}\
    @keyframes grow{from{transform:scale(1)}to{transform:scale(1.4)}}";

/// The periodic table of the pattern lab: 118 hexagons, each clipped, each hoverable.
///
/// The shape of the periodic table matters here: every hexagon is a `clip-path` polygon, so
/// every one of them is rastered rather than drawn with a GPUI primitive. Hovering one scales
/// it, which is the workload the raster cache has to keep cheap.
#[must_use]
pub fn periodic_table() -> String {
    let mut parts = vec![String::from("<div id=table class=table>")];
    for index in 0..118 {
        // A hexagon: six points around the middle of a cell.
        let (w, h) = (60.0_f32, 52.0_f32);
        let points = [
            (w * 0.25, 0.0),
            (w * 0.75, 0.0),
            (w, h * 0.5),
            (w * 0.75, h),
            (w * 0.25, h),
            (0.0, h * 0.5),
        ];
        let polygon = points
            .iter()
            .map(|(x, y)| format!("{x}px {y}px"))
            .collect::<Vec<_>>()
            .join(",");
        parts.push(format!(
            "<div id=cell{index} class=cell style=\"clip-path:polygon({polygon})\">\
             <span>{index}</span></div>"
        ));
    }
    parts.push(String::from("</div>"));
    parts.join("")
}
/// The stylesheet for [`periodic_table`].
pub const PERIODIC_TABLE_CSS: &str = "body{margin:0;font:13px sans-serif;background:#111}\
    .table{display:grid;grid-template-columns:repeat(18,60px);gap:2px;width:1100px}\
    .cell{width:60px;height:52px;background:#4a7fd4;display:grid;place-items:center;\
     color:#fff;transition:transform 120ms ease-out}\
    .cell:hover{transform:scale(1.18);background:#7aa7ee}";

/// A long strip of cards, each animating on a view timeline as it crosses the scrollport.
///
/// This is the scroll-timeline lab: many `view(inline)` timelines run at once, so a single
/// scroll makes the engine read every subject's position against the scrollport.
#[must_use]
pub fn view_timeline_strip(count: usize) -> String {
    let mut parts = vec![String::from("<div id=scroller><div id=strip>")];
    for index in 0..count {
        parts.push(format!("<div id=card{index} class=card>Card {index}</div>"));
    }
    parts.push(String::from("</div></div>"));
    parts.join("")
}

/// The stylesheet for [`view_timeline_strip`].
pub const VIEW_TIMELINE_CSS: &str = "body{margin:0;font:15px sans-serif}\
    #scroller{width:900px;height:400px;overflow-x:auto;overflow-y:hidden}\
    #strip{display:flex;gap:16px;padding:16px}\
    .card{flex:none;width:260px;height:340px;border-radius:20px;background:#c0d8f0;\
     display:grid;place-items:center;animation:fade linear both;\
     animation-timeline:view(inline)}\
    @keyframes fade{from{opacity:.25;transform:scale(.9)}to{opacity:1;transform:scale(1)}}";

/// The element with `id`, or the error the engine gives for a missing one.
///
/// # Errors
///
/// Returns [`EngineError::NodeNotFound`] when the document has no element with that id.
pub fn node(doc: &EngineDocument, id: &str) -> Result<NodeId, EngineError> {
    doc.element_by_id(id)
        .ok_or(EngineError::NodeNotFound(NodeId(0)))
}

/// Puts `state` on the element with `id`, so the cascade sees it in the next resolve.
///
/// # Errors
///
/// Returns [`EngineError::NodeNotFound`] when the document has no element with that id, and
/// whatever the engine gives when the state cannot be set.
pub fn set_state(
    doc: &mut EngineDocument,
    id: &str,
    state: ElementState,
    on: bool,
) -> Result<(), EngineError> {
    let node = node(doc, id)?;
    doc.set_state(node, state, on)
}

/// Scrolls the element with `id` by `x` and `y` CSS pixels.
///
/// # Errors
///
/// Returns [`EngineError::NodeNotFound`] when the document has no element with that id, and
/// whatever the engine gives when the element does not scroll.
pub fn scroll_by(doc: &mut EngineDocument, id: &str, x: f32, y: f32) -> Result<(), EngineError> {
    let node = node(doc, id)?;
    doc.scroll_to(node, Point::new(Px(x), Px(y)))?;
    Ok(())
}
