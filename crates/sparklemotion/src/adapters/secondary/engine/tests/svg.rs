use std::fmt::Write as _;
use std::io::Cursor;

use super::support::{by_id, page, rect, styled, xywh};
use crate::adapters::secondary::engine::EngineDocument;
use crate::adapters::secondary::engine::svg::{
    embedded_image, intrinsic_size, parse, render, transcode,
};
use crate::domain::item::DisplayItem;
use crate::domain::resources::ImageData as Pixels;
use std::sync::Arc;

/// A 4 by 4 opaque red PNG.
fn red_png() -> Vec<u8> {
    let image = image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]));
    let mut png = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("encodes");
    png
}

/// `data:<mime>,<bytes>` with every byte percent-encoded.
fn data_url(mime: &str, bytes: &[u8]) -> String {
    let mut out = format!("data:{mime},");
    for byte in bytes {
        write!(out, "%{byte:02X}").expect("a String takes any text");
    }
    out
}

fn drawn(source: &str) -> Vec<u8> {
    let tree = parse(source).expect("parses");
    render(&tree, 4, 4).expect("draws")
}

fn opaque(pixels: &[u8]) -> usize {
    pixels.chunks(4).filter(|p| p.get(3) == Some(&255)).count()
}

#[test]
fn an_image_href_never_reads_a_file() {
    let path =
        std::env::temp_dir().join(format!("sparklemotion-svg-red-{}.png", std::process::id()));
    std::fs::write(&path, red_png()).expect("writes");
    let svg = |href: &str| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="4" height="4"><image href="{href}" width="4" height="4"/><image xlink:href="{href}" width="4" height="4"/></svg>"#
        )
    };
    let from_file = drawn(&svg(&path.display().to_string()));
    let from_file_url = drawn(&svg(&format!("file://{}", path.display())));
    let from_data = drawn(&svg(&data_url("image/png", &red_png())));
    std::fs::remove_file(&path).expect("removes");
    assert_eq!(opaque(&from_file), 0, "a path draws nothing");
    assert_eq!(opaque(&from_file_url), 0, "a file URL draws nothing");
    assert_eq!(opaque(&from_data), 16, "the same PNG as a data URL draws");
}

#[test]
fn nested_svg_and_unlisted_types_are_refused() {
    let inner = r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4" fill="red"/></svg>"#;
    for (mime, bytes) in [
        ("image/svg+xml", inner.as_bytes().to_vec()),
        ("text/plain", inner.as_bytes().to_vec()),
        ("image/bmp", red_png()),
    ] {
        let source = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><image href="{}" width="4" height="4"/></svg>"#,
            data_url(mime, &bytes)
        );
        assert_eq!(opaque(&drawn(&source)), 0, "{mime}");
    }
}

#[test]
fn a_huge_embedded_image_is_refused_from_its_header() {
    // A PNG header that claims 65536 by 65536 pixels: refused before any decoding.
    let mut png = red_png();
    png.splice(16..24, [0, 1, 0, 0, 0, 1, 0, 0]);
    assert!(embedded_image("image/png", Arc::new(png)).is_none());
    assert!(embedded_image("image/png", Arc::new(red_png())).is_some());
}

#[test]
fn a_doctype_is_refused() {
    let entity = r#"<?xml version="1.0"?><!DOCTYPE svg [<!ENTITY x "y">]><svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"/>"#;
    assert!(parse(entity).is_none());
    assert!(transcode(entity.as_bytes()).is_none());
}

#[test]
fn intrinsic_sizes_follow_attributes_then_the_view_box() {
    assert_eq!(intrinsic_size(Some("24"), Some("12px"), None), (24, 12));
    assert_eq!(
        intrinsic_size(Some("40"), None, Some("0 0 20 10")),
        (40, 20)
    );
    assert_eq!(
        intrinsic_size(None, Some("30"), Some("0,0,20,10")),
        (60, 30)
    );
    assert_eq!(intrinsic_size(None, None, Some("0 0 16 16")), (16, 16));
    assert_eq!(intrinsic_size(None, None, None), (300, 150));
    assert_eq!(intrinsic_size(Some("50%"), None, None), (300, 150));
    assert_eq!(intrinsic_size(Some("1e9"), Some("-3"), None), (4096, 150));
}

#[test]
fn a_fetched_svg_becomes_a_png_of_its_size() {
    let svg = br#"<!-- icon --><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 5" width="20"><rect width="10" height="5" fill="red"/></svg>"#;
    let png = transcode(svg).expect("transcodes");
    let image = image::load_from_memory(&png).expect("decodes").to_rgba8();
    assert_eq!(image.dimensions(), (20, 10));
    assert_eq!(image.get_pixel(10, 5).0, [255, 0, 0, 255]);
    assert!(transcode(b"p { color: red }").is_none());
    assert!(transcode(b"<html><body>not svg</body></html>").is_none());
}

/// The RGBA of the image the display list draws for `id`.
fn svg_pixels(doc: &EngineDocument, id: &str) -> (u32, u32, Vec<u8>) {
    let node = by_id(doc, id);
    let build = doc.build_display_list().expect("builds");
    let resource = build
        .list
        .items()
        .iter()
        .find_map(|item| match item {
            DisplayItem::Image(image) if image.node == node => Some(image.resource),
            _ => None,
        })
        .expect("the svg is drawn");
    match build.resources.image(resource) {
        Some(Pixels::Rgba8 {
            width,
            height,
            pixels,
        }) => (*width, *height, pixels.to_vec()),
        other => panic!("not RGBA: {other:?}"),
    }
}

#[test]
fn inline_svg_lays_out_and_draws_with_its_current_color() {
    let doc = styled(
        r#"<p style="color: rgb(0, 0, 255)"><svg id=icon width="20" height="10" viewBox="0 0 2 1"><rect width="2" height="1" fill="currentColor"/></svg></p>
           <svg id=wide viewBox="0 0 40 20" style="width: 80px; display: block"><circle cx="20" cy="10" r="5"/></svg>
           <svg id=plain style="display: block"></svg>"#,
        "body { margin: 0 }",
    );
    let (_, _, w, h) = xywh(rect(&doc, "icon"));
    assert_eq!((w, h), (20.0, 10.0));
    let (_, _, w, h) = xywh(rect(&doc, "wide"));
    assert_eq!((w, h), (80.0, 40.0), "the height follows the viewBox ratio");
    let (_, _, w, h) = xywh(rect(&doc, "plain"));
    assert_eq!((w, h), (300.0, 150.0));
    let (width, height, pixels) = svg_pixels(&doc, "icon");
    assert_eq!((width, height), (20, 10));
    assert!(
        pixels.chunks(4).all(|p| p == [0, 0, 255, 255]),
        "currentColor is the paragraph's blue"
    );
}

#[test]
fn document_css_paints_inline_svg_as_a_browser_does() {
    // Four 1x1 cells: a CSS fill on the svg, a rule that beats a child's own attribute, an
    // inherited fill that does not, and a gradient defined in another `<svg>` of the page.
    let doc = styled(
        r##"<svg width=0 height=0><defs><linearGradient id=g><stop offset=0 stop-color="#00f"/><stop offset=1 stop-color="#00f"/></linearGradient></defs></svg>
           <svg id=s class=icon width="4" height="1" viewBox="0 0 4 1">
             <rect width="1" height="1"/>
             <rect class=hit x="1" width="1" height="1" fill="black"/>
             <rect x="2" width="1" height="1" fill="#ff0"/>
             <rect class=grad x="3" width="1" height="1"/>
           </svg>
           <svg id=line width="4" height="4" viewBox="0 0 4 4"><rect x="0.5" y="0.5" width="3" height="3"/></svg>"##,
        "body{margin:0} .icon{fill:rgb(255,0,0)} .icon .hit{fill:rgb(0,255,0)} .grad{fill:url(#g)}\
         #line{fill:none;stroke:rgb(255,0,0);stroke-width:1}",
    );
    let (_, _, pixels) = svg_pixels(&doc, "s");
    let cell = |i: usize| pixels.get(i * 4..i * 4 + 4).map(<[u8]>::to_vec);
    assert_eq!(cell(0), Some(vec![255, 0, 0, 255]), "the svg's CSS fill");
    assert_eq!(
        cell(1),
        Some(vec![0, 255, 0, 255]),
        "a rule beats the attribute"
    );
    assert_eq!(
        cell(2),
        Some(vec![255, 255, 0, 255]),
        "an inherited fill does not"
    );
    assert_eq!(
        cell(3),
        Some(vec![0, 0, 255, 255]),
        "a gradient from another svg"
    );
    let (_, _, line) = svg_pixels(&doc, "line");
    let at = |x: usize, y: usize| {
        line.get((y * 4 + x) * 4..(y * 4 + x) * 4 + 4)
            .map(<[u8]>::to_vec)
    };
    assert_eq!(at(1, 0), Some(vec![255, 0, 0, 255]), "the CSS stroke");
    assert_eq!(
        at(1, 1).and_then(|p| p.get(3).copied()),
        Some(0),
        "fill: none"
    );
}

#[test]
fn an_inline_svg_image_href_to_a_file_draws_nothing() {
    let path = std::env::temp_dir().join(format!(
        "sparklemotion-svg-inline-{}.png",
        std::process::id()
    ));
    std::fs::write(&path, red_png()).expect("writes");
    let doc = page(&format!(
        r#"<svg id=s width="4" height="4"><image href="{}" width="4" height="4"/></svg>"#,
        path.display()
    ));
    let (_, _, pixels) = svg_pixels(&doc, "s");
    std::fs::remove_file(&path).expect("removes");
    assert_eq!(opaque(&pixels), 0);
}

#[test]
fn editing_an_inline_svg_draws_it_again() {
    let mut doc = page(
        r#"<svg id=s width="2" height="2"><rect id=r width="2" height="2" fill="red"/></svg>"#,
    );
    let (_, _, before) = svg_pixels(&doc, "s");
    assert_eq!(before.get(..4), Some([255, 0, 0, 255].as_slice()));
    let r = by_id(&doc, "r");
    doc.set_attribute(r, "fill", "lime").expect("sets");
    doc.resolve(0.0).expect("resolves");
    let (_, _, after) = svg_pixels(&doc, "s");
    assert_eq!(after.get(..4), Some([0, 255, 0, 255].as_slice()));
}
