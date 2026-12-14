//! Failure paths: each one renders something sensible and is reported once, with its URL.

use super::support::{MapLoader, fake_font, options};
use crate::adapters::secondary::engine::{EngineDocument, Limits, LoadError};
use crate::domain::geometry::Rect;

const ONE_PIXEL_PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

fn page(html: &str, loader: &MapLoader) -> EngineDocument {
    let mut doc =
        EngineDocument::from_html(html, options(loader, Limits::default())).expect("parses");
    doc.resolve(0.0).expect("resolve");
    doc
}

fn rect(doc: &EngineDocument, id: &str) -> Rect {
    doc.rect_of(doc.element_by_id(id).expect("element"))
        .expect("rect")
}

#[test]
fn hardening_failure_a_missing_image_keeps_its_box_and_the_page_goes_on() {
    let html = "<body><img id=i src=gone.png alt='a photo' width=40 height=30>\
                <div id=after style='height:7px'></div></body>";
    let doc = page(html, &MapLoader::default());
    let i = rect(&doc, "i");
    assert_eq!(
        (i.size.width.0, i.size.height.0),
        (40.0, 30.0),
        "an empty box of the declared size"
    );
    assert_eq!(rect(&doc, "after").size.height.0, 7.0);
    let errors = doc.take_resource_errors();
    assert!(
        matches!(errors.as_slice(), [LoadError::NotFound { url }] if url.ends_with("/gone.png")),
        "{errors:?}"
    );
}

#[test]
fn hardening_failure_a_missing_image_without_a_size_collapses_without_breaking_layout() {
    let html = "<body><p id=before>text</p><img id=i src=gone.png alt='a photo'><div id=after style='height:7px'></div></body>";
    let doc = page(html, &MapLoader::default());
    let i = rect(&doc, "i");
    assert!(i.size.width.0 >= 0.0 && i.size.height.0 >= 0.0, "{i:?}");
    assert_eq!(rect(&doc, "after").size.height.0, 7.0);
    assert!(rect(&doc, "before").size.height.0 > 0.0);
}

#[test]
fn hardening_failure_the_same_missing_image_is_reported_once() {
    let html = "<body><img src=gone.png><img src=gone.png><div style='background:url(gone.png)'>x</div></body>";
    let doc = page(html, &MapLoader::default());
    let errors = doc.take_resource_errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
}

#[test]
fn hardening_failure_a_corrupt_image_is_reported_and_leaves_an_empty_box() {
    let loader = MapLoader::new([
        ("/text.png", b"this is not an image".to_vec()),
        ("/empty.png", Vec::new()),
        ("/cut.png", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0".to_vec()),
    ]);
    let html = "<body><img id=a src=text.png width=10 height=10>\
                <img id=b src=empty.png width=10 height=10>\
                <img id=c src=cut.png width=10 height=10></body>";
    let doc = page(html, &loader);
    for id in ["a", "b", "c"] {
        assert_eq!(rect(&doc, id).size.width.0, 10.0, "{id}");
    }
    let errors = doc.take_resource_errors();
    assert_eq!(errors.len(), 3, "{errors:?}");
    assert!(
        errors.iter().all(|e| matches!(
            e,
            LoadError::Undecodable {
                what: "image",
                url: _
            }
        )),
        "{errors:?}"
    );
    assert!(doc.take_resource_errors().is_empty(), "reported once");
    // Resolving again does not report them again.
    let mut doc = doc;
    doc.resolve(1.0).expect("resolve");
    assert_eq!(doc.take_resource_errors(), []);
}

#[test]
fn hardening_failure_a_good_image_is_not_reported() {
    let html = format!("<body><img id=a src='{ONE_PIXEL_PNG}'></body>");
    let doc = page(&html, &MapLoader::default());
    assert_eq!(doc.take_resource_errors(), []);
    assert_eq!(
        rect(&doc, "a").size.width.0,
        1.0,
        "the image decoded to its own size"
    );
}

#[test]
fn hardening_failure_a_broken_font_falls_back_to_the_default_family() {
    let broken: Vec<(&str, Vec<u8>)> = vec![
        (
            "/garbage.woff2",
            b"this is plainly not a font file at all, just text".to_vec(),
        ),
        ("/empty.ttf", Vec::new()),
        ("/header-only.ttf", vec![0, 1, 0, 0, 0, 3]),
        ("/lying.woff2", {
            let mut v = b"wOF2".to_vec();
            v.resize(48, 0);
            v
        }),
        ("/junk.ttf", fake_font(200)),
    ];
    for (path, bytes) in broken {
        let loader = MapLoader::new([(path, bytes)]);
        let family = |face: &str| {
            format!(
                "<head><style>{face}\
                 .t{{display:inline-block;font-size:20px;font-family:{};}}</style></head>\
                 <body><span id=t class=t>Hamburgefonstiv</span></body>",
                if face.is_empty() {
                    "serif"
                } else {
                    "Broken, serif"
                }
            )
        };
        let reference = page(&family(""), &loader);
        let with_font = page(
            &family(&format!(
                "@font-face{{font-family:Broken;src:url({})}}",
                &path[1..]
            )),
            &loader,
        );
        let (r, w) = (rect(&reference, "t"), rect(&with_font, "t"));
        assert_eq!(
            (w.size.width.0, w.size.height.0),
            (r.size.width.0, r.size.height.0),
            "{path}: text falls back to the next family"
        );
        assert!(w.size.width.0 > 0.0, "{path}: the text still has a width");
    }
}

#[test]
fn hardening_failure_a_font_with_a_broken_header_is_reported() {
    let loader = MapLoader::new([("/bad.ttf", fake_font(200))]);
    let html = "<head><style>@font-face{font-family:F;src:url(bad.ttf)}p{font-family:F}</style></head><body><p>x</p></body>";
    let doc = page(html, &loader);
    let errors = doc.take_resource_errors();
    assert!(
        matches!(errors.as_slice(), [LoadError::Undecodable { what: "font", url }] if url.ends_with("/bad.ttf")),
        "{errors:?}"
    );
}

#[test]
fn hardening_failure_invalid_css_drops_the_rule_and_keeps_the_rest() {
    let cases = [
        "#a{height:} #b{height:20px}",
        "#a{height:10px #b{height:20px}",
        "@@@ {} #b{height:20px}",
        "#a{height:oops;;;;} ] ) } #b{height:20px}",
        "#a{unknown-property:1} #a{height:oops} #b{height:20px}",
        "#a:nonsense(((){height:10px} #b{height:20px}",
        "#a{height:calc(} #b{height:20px}",
        "@media {{ #b{height:20px}",
    ];
    for css in cases {
        let html = format!(
            "<head><style>{css}</style></head><body><div id=a></div><div id=b></div></body>"
        );
        let doc = page(&html, &MapLoader::default());
        assert_eq!(
            rect(&doc, "a").size.height.0,
            0.0,
            "{css}: the bad rule did not apply"
        );
        // What follows a parse error may or may not survive, as in a browser; the page itself
        // still lays out and the box exists.
        let _ = rect(&doc, "b");
    }
    // A bad rule between two good ones affects neither.
    let html = "<head><style>#a{height:10px} #x{height:} #b{height:20px}</style></head><body><div id=a></div><div id=b></div></body>";
    let doc = page(html, &MapLoader::default());
    assert_eq!(rect(&doc, "a").size.height.0, 10.0);
    assert_eq!(rect(&doc, "b").size.height.0, 20.0);
}

#[test]
fn hardening_failure_invalid_css_in_an_added_or_linked_sheet_does_not_error() {
    let loader = MapLoader::new([("/bad.css", b"#a{height:} {{{ #a{height:5px}".to_vec())]);
    let html = "<head><link rel=stylesheet href=bad.css></head><body><div id=a></div></body>";
    let mut doc = page(html, &loader);
    assert!(
        doc.add_stylesheet("}}} #a{width:10px").is_ok(),
        "the engine drops it as a browser does"
    );
    doc.resolve(0.0).expect("resolve");
    assert!(
        doc.take_resource_errors().is_empty(),
        "a parse error is not a load error"
    );
}

#[test]
fn hardening_failure_garbage_html_still_produces_a_document() {
    for html in [
        "",
        "\0\0\0",
        "<<<<>>>>",
        "</div></div></p>",
        "<a<b<c",
        "&&&;&#x110000;&#xD800;",
        "<p id=\"a>x",
    ] {
        let mut doc =
            EngineDocument::from_html(html, options(&MapLoader::default(), Limits::default()))
                .expect("garbage is a document, not an error");
        doc.resolve(0.0).expect("resolve");
        assert!(doc.root().is_some(), "{html:?}");
    }
}
