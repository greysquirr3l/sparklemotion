//! Resource loading through the caller's loader, and the limits seam.

use std::fmt::Write as _;

use super::support::rect;
use crate::adapters::secondary::engine::{
    EmbeddedLoader, EngineDocument, EngineError, EngineOptions, LimitKind, Limits, LoadError,
    ResourceLoader, ResourceUrl,
};

const SHEET: &[u8] = b"#a{height:77px}";

fn options() -> EngineOptions {
    EngineOptions::default()
        .with_base_url("embedded://app/index.html")
        .with_loader(EmbeddedLoader::new([("/app.css", SHEET)]))
}

#[test]
fn linked_stylesheets_load_through_the_caller_supplied_loader() {
    let html = "<head><link rel=stylesheet href=app.css></head><body><div id=a></div></body>";
    let mut doc = EngineDocument::from_html(html, options()).expect("parses");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(rect(&doc, "a").size.height.0, 77.0);
    assert_eq!(doc.take_resource_errors(), Vec::new());
}

#[test]
fn a_missing_resource_is_recorded_with_its_url_and_does_not_block_layout() {
    let html = "<head><link rel=stylesheet href=gone.css></head><body><div id=a style='height:5px'></div></body>";
    let mut doc = EngineDocument::from_html(html, options()).expect("parses");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(rect(&doc, "a").size.height.0, 5.0);
    let errors = doc.take_resource_errors();
    assert!(
        matches!(errors.as_slice(), [LoadError::NotFound { url }] if url.ends_with("/gone.css")),
        "{errors:?}"
    );
    assert!(
        doc.take_resource_errors().is_empty(),
        "errors are taken once"
    );
}

#[test]
fn network_urls_are_refused_even_with_a_loader() {
    let html = "<head><link rel=stylesheet href='https://example.com/a.css'></head><body><div id=a></div></body>";
    let mut doc = EngineDocument::from_html(html, options()).expect("parses");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(
        doc.take_resource_errors(),
        [LoadError::NetworkDisabled {
            url: "https://example.com/a.css".to_owned()
        }]
    );
}

#[test]
fn a_loader_may_serve_a_network_url_from_a_local_file() {
    // A page that asks Google Fonts for a font gets the repository's own copy, so a
    // loader can answer a network URL. A loader that does not serve the scheme leaves the
    // network disabled, which is what the test above holds.
    struct Fonts;
    impl ResourceLoader for Fonts {
        fn load(&self, url: &ResourceUrl, _max_bytes: Option<usize>) -> Result<Vec<u8>, LoadError> {
            if url
                .as_str()
                .starts_with("https://fonts.googleapis.com/css2")
            {
                Ok(b"#a{height:33px}".to_vec())
            } else {
                Err(LoadError::UnsupportedScheme {
                    url: url.as_str().to_owned(),
                })
            }
        }
    }
    let opts = EngineOptions::default()
        .with_base_url("embedded://app/index.html")
        .with_loader(Fonts);
    let html = "<head><link rel=stylesheet href='https://fonts.googleapis.com/css2?family=Inter'></head><body><div id=a></div></body>";
    let mut doc = EngineDocument::from_html(html, opts).expect("parses");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(rect(&doc, "a").size.height.0, 33.0);
    assert_eq!(doc.take_resource_errors(), Vec::new());
}

#[test]
fn no_loader_means_no_loading_and_says_so() {
    let html = "<head><link rel=stylesheet href=app.css></head><body><div id=a style='height:9px'></div></body>";
    let opts = EngineOptions::default().with_base_url("embedded://app/index.html");
    let mut bare = EngineDocument::from_html(html, opts).expect("parses");
    bare.resolve(0.0).expect("resolve");
    assert_eq!(rect(&bare, "a").size.height.0, 9.0);
    assert_eq!(
        bare.take_resource_errors(),
        [LoadError::NoLoader {
            url: "embedded://app/app.css".to_owned()
        }]
    );
    let network = "<head><link rel=stylesheet href='https://example.com/a.css'></head>";
    let mut bare = EngineDocument::from_html(network, EngineOptions::default()).expect("parses");
    bare.resolve(0.0).expect("resolve");
    assert_eq!(
        bare.take_resource_errors(),
        [LoadError::NetworkDisabled {
            url: "https://example.com/a.css".to_owned()
        }]
    );
}

#[test]
fn small_data_urls_load_and_oversized_ones_are_refused_naming_the_limit() {
    let sheet = "data:text/css,%23a%7Bheight:99px%7D";
    let big = format!("data:text/css,{}", "a".repeat(70_000));
    let html = format!(
        "<head><link rel=stylesheet href='{sheet}'><link rel=stylesheet href='{big}'></head>\
         <body><div id=a style='height:5px'></div></body>"
    );
    let mut doc = EngineDocument::from_html(&html, options()).expect("parses");
    doc.resolve(0.0).expect("resolve");
    let errors = doc.take_resource_errors();
    assert!(
        matches!(
            errors.as_slice(),
            [LoadError::LimitExceeded {
                limit: LimitKind::DataUrlBytes,
                url: _,
                observed: _,
                max: _
            }]
        ),
        "{errors:?}"
    );
}

#[test]
fn a_failed_image_load_is_recorded_and_layout_goes_on() {
    let html = "<body><div id=a style='height:5px'></div><img src=gone.png></body>";
    let mut doc = EngineDocument::from_html(html, options()).expect("parses");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(rect(&doc, "a").size.height.0, 5.0);
    let errors = doc.take_resource_errors();
    assert!(
        matches!(errors.as_slice(), [LoadError::NotFound { url }] if url.ends_with("/gone.png")),
        "{errors:?}"
    );
}

#[test]
fn a_failed_font_load_is_recorded_and_layout_goes_on() {
    let html = "<head><style>@font-face{font-family:Gone;src:url(gone.woff2)}\
                #a{font-family:Gone;height:6px}</style></head><body><div id=a>x</div></body>";
    let mut doc = EngineDocument::from_html(html, options()).expect("parses");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(rect(&doc, "a").size.height.0, 6.0);
    let errors = doc.take_resource_errors();
    assert!(
        matches!(errors.as_slice(), [LoadError::NotFound { url }] if url.ends_with("/gone.woff2")),
        "{errors:?}"
    );
}

#[test]
fn a_document_with_many_failing_images_keeps_a_bounded_error_list() {
    // Blitz asks once per distinct URL, so each image needs its own.
    let mut images = String::new();
    for i in 0..2000 {
        write!(images, "<img src=gone{i}.png>").expect("writing to a String");
    }
    let html = format!("<body>{images}</body>");
    let mut doc = EngineDocument::from_html(&html, options()).expect("parses");
    doc.resolve(0.0).expect("resolve");
    let errors = doc.take_resource_errors();
    assert!(errors.len() <= 257, "{} errors kept", errors.len());
    assert!(
        matches!(errors.last(), Some(LoadError::Overflow { dropped }) if *dropped > 0),
        "the loss is visible: {:?}",
        errors.last()
    );
}

#[test]
fn the_base_url_must_be_absolute() {
    let err = EngineDocument::from_html("<p>", EngineOptions::default().with_base_url("not a url"));
    assert!(matches!(err, Err(EngineError::InvalidBaseUrl { url }) if url == "not a url"));
}

#[test]
fn text_and_resource_limits_are_enforced() {
    let limits = Limits::default()
        .with_max_text_bytes(16)
        .with_max_resource_bytes(4)
        .with_limit(LimitKind::StylesheetBytes, 16);
    let big = EngineDocument::from_html(
        &"x".repeat(17),
        EngineOptions::default().with_limits(limits),
    );
    assert!(matches!(
        big,
        Err(EngineError::LimitExceeded {
            limit: LimitKind::HtmlBytes,
            observed: 17,
            max: 16
        })
    ));
    let mut doc = EngineDocument::from_html("<p>", EngineOptions::default().with_limits(limits))
        .expect("parses");
    assert!(matches!(
        doc.add_stylesheet(&"a".repeat(40)),
        Err(EngineError::LimitExceeded {
            limit: LimitKind::StylesheetBytes,
            observed: _,
            max: _
        })
    ));
    let html = "<head><link rel=stylesheet href=app.css></head>";
    let opts = options().with_limits(Limits::default().with_max_resource_bytes(4));
    let mut doc = EngineDocument::from_html(html, opts).expect("parses");
    doc.resolve(0.0).expect("resolve");
    assert!(matches!(
        doc.take_resource_errors().as_slice(),
        [LoadError::TooLarge {
            url: _,
            size: _,
            limit: _
        }]
    ));
}
