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

#[test]
fn background_clip_text_paints_no_block_over_the_text_and_is_reported() {
    let b = page(
        "<h1>Hi</h1><h2>Ho</h2>",
        "h1{margin:0;color:transparent;background:linear-gradient(red,blue);\
         -webkit-background-clip:text;background-clip:text}\
         h2{margin:0;background:linear-gradient(red,blue)}",
    );
    // Only the h2 gradient is painted; both texts stay.
    assert_eq!(fill_count(&b), 1);
    assert_eq!(run_count(&b), 2);
    assert_eq!(
        count(&b, DiagnosticKind::BackgroundClipTextUnsupported),
        Some(1)
    );
}

#[test]
fn background_clip_text_in_a_style_attribute_and_inside_media_is_found() {
    let b = page(
        "<p style='background:#f00;background-clip:text;color:transparent'>a</p>\
         <p class=m style='background:#0f0'>b</p>",
        "@media (min-width:1px){.m{background:#00f;background-clip:text}}",
    );
    assert_eq!(fill_count(&b), 0);
    assert_eq!(
        count(&b, DiagnosticKind::BackgroundClipTextUnsupported),
        Some(2)
    );
}

#[test]
fn other_clip_values_are_not_reported() {
    let b = page(
        "<div>x</div>",
        "div{background:#f00;background-clip:content-box;padding:2px}",
    );
    assert_eq!(
        count(&b, DiagnosticKind::BackgroundClipTextUnsupported),
        None
    );
    assert_eq!(fill_count(&b), 1);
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
