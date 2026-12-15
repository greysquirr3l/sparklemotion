//! CSS the style engine or the domain cannot carry, and the diagnostics that say so.

use super::support::{build, items};
use crate::domain::build_report::{DiagnosticKind, DisplayListBuild};
use crate::domain::item::DisplayItem;

fn page(body: &str, css: &str) -> DisplayListBuild {
    build(
        &format!("<body>{body}</body>"),
        &format!("html,body{{margin:0}}{css}"),
    )
}

fn count(b: &DisplayListBuild, kind: DiagnosticKind) -> Option<usize> {
    b.diagnostics
        .iter()
        .find(|d| d.kind == kind)
        .map(|d| d.count)
}

fn fill_count(b: &DisplayListBuild) -> usize {
    items(b)
        .iter()
        .filter(|i| matches!(i, DisplayItem::Fill(_)))
        .count()
}

fn run_count(b: &DisplayListBuild) -> usize {
    items(b)
        .iter()
        .filter(|i| matches!(i, DisplayItem::GlyphRun(_)))
        .count()
}

/// For each fill of the flat list: the node of the text clip it sits in (`None` outside one)
/// and how many glyph runs that clip is cut to.
fn fills_and_clips(b: DisplayListBuild) -> Vec<Option<(crate::domain::ids::NodeId, usize)>> {
    use crate::domain::clip::ClipShape;
    let flat = super::support::flat(b);
    let mut open: Vec<Option<(crate::domain::ids::NodeId, usize)>> = Vec::new();
    let mut out = Vec::new();
    for item in items(&flat) {
        match item {
            DisplayItem::PushClip(clip) => open.push(match &clip.shape {
                ClipShape::Text(text) => Some((clip.node, text.runs.len())),
                _ => None,
            }),
            DisplayItem::PopClip(_) => {
                open.pop();
            }
            DisplayItem::Fill(_) => out.push(open.iter().rev().find_map(|c| *c)),
            _ => {}
        }
    }
    out
}

#[test]
fn background_clip_text_paints_the_background_cut_to_the_glyphs() {
    let b = page(
        "<h1>Hi</h1><h2>Ho</h2>",
        "h1{margin:0;color:transparent;background:linear-gradient(red,blue);\
         -webkit-background-clip:text;background-clip:text}\
         h2{margin:0;background:linear-gradient(red,blue)}",
    );
    // The h1 gradient inside a clip to the h1's one run, then the h2 gradient unclipped. The
    // clipped background comes before the text it is cut to, and both texts stay.
    assert_eq!(run_count(&b), 2);
    let fills = fills_and_clips(b.clone());
    assert_eq!(fills.len(), 2, "{fills:?}");
    assert!(matches!(fills.first(), Some(Some((_, 1)))), "{fills:?}");
    assert_eq!(fills.get(1), Some(&None));
    let flat = super::support::flat(b);
    let order: Vec<&str> = items(&flat)
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Fill(_) => Some("fill"),
            DisplayItem::GlyphRun(_) => Some("text"),
            _ => None,
        })
        .collect();
    assert_eq!(order, ["fill", "text", "fill", "text"]);
    assert_eq!(count_any(&flat), 0, "nothing is reported");
}

fn count_any(b: &DisplayListBuild) -> usize {
    b.diagnostics.iter().map(|d| d.count).sum()
}

#[test]
fn background_clip_text_reaches_inline_elements_and_nested_blocks() {
    // An inline span and a card whose text sits in nested paragraphs: the span clips to its
    // own run, the card to both paragraphs' runs, one clip per paragraph.
    let b = page(
        "<p>a <span>clipped</span> b</p><div class=card><p>one</p><p>two</p></div>",
        "p{margin:0}span{background:linear-gradient(red,blue);background-clip:text}\
         .card{background:linear-gradient(red,blue);-webkit-background-clip:text}",
    );
    let clipped: Vec<usize> = fills_and_clips(b)
        .into_iter()
        .map(|c| c.map_or(0, |(_, runs)| runs))
        .collect();
    assert_eq!(clipped, [1, 1, 1], "span, then the card once per paragraph");
}

#[test]
fn a_later_background_clip_turns_the_clip_to_text_off() {
    let b = page(
        "<p class='t off'>a</p>",
        "p{margin:0;background:#f00}.t{background-clip:text}.off{background-clip:border-box}",
    );
    assert_eq!(fills_and_clips(b), [None]);
}

#[test]
fn only_the_layers_listed_as_text_clip_to_text() {
    // The top gradient clips to the text; the one under it paints the padding box as usual.
    let b = page(
        "<p>a</p>",
        "p{margin:0;padding:4px;color:transparent;\
         background-image:linear-gradient(red,red),linear-gradient(blue,blue);\
         background-clip:text,padding-box}",
    );
    let clips: Vec<Option<usize>> = fills_and_clips(b)
        .into_iter()
        .map(|c| c.map(|(_, runs)| runs))
        .collect();
    assert_eq!(clips, [None, Some(1)]);
}

#[test]
fn the_background_shorthand_can_clip_to_text_and_a_later_one_turns_it_off() {
    let b = page(
        "<p class=t>a</p><p class='t off'>b</p>",
        "p{margin:0}.t{background:linear-gradient(red,blue) text}.off{background:#f00}",
    );
    let clipped: Vec<bool> = fills_and_clips(b).iter().map(Option::is_some).collect();
    assert_eq!(clipped, [true, false]);
}

#[test]
fn a_background_from_another_stylesheet_or_a_style_attribute_turns_the_clip_off() {
    // The clip is set in the first sheet; a sheet with no `text` anywhere, and a `style`
    // attribute, override it, as the cascade says.
    let b = page(
        "<p class=t>a</p><p class='t off'>b</p><p class=t style='background:#00f'>c</p>\
         <style>p.off{background:#f00}</style>",
        "p{margin:0}.t{background:linear-gradient(red,blue);background-clip:text}",
    );
    let clipped: Vec<bool> = fills_and_clips(b).iter().map(Option::is_some).collect();
    assert_eq!(clipped, [true, false, false]);
}

#[test]
fn other_clip_values_paint_the_box() {
    let b = page(
        "<div>x</div>",
        "div{background:#f00;background-clip:content-box;padding:2px}",
    );
    assert_eq!(fill_count(&b), 1);
    assert_eq!(fills_and_clips(b), [None]);
}

#[test]
fn only_the_first_mask_layer_is_applied_and_the_rest_are_reported() {
    let two = page(
        "<div></div>",
        "div{width:20px;height:20px;background:red;\
         mask-image:linear-gradient(#000,transparent),linear-gradient(#000,#000)}",
    );
    assert_eq!(count(&two, DiagnosticKind::MaskLayersDropped), Some(1));
    let one = page(
        "<div></div>",
        "div{width:20px;height:20px;background:red;mask-image:linear-gradient(#000,transparent)}",
    );
    assert_eq!(count(&one, DiagnosticKind::MaskLayersDropped), None);
}
