//! A corpus of hostile documents. Each one trips the limit it is built to trip, with default
//! limits, and none is allowed to take long.
//!
//! The inputs are sized to be over a limit by a wide margin but small in absolute terms (at
//! most about a megabyte), and the scans stop at the first crossing, so each case costs
//! microseconds of scanning and builds no tree. Memory use is measured separately in
//! `tests/hardening_memory.rs`.

use std::time::{Duration, Instant};

use super::support::{MapLoader, base, each, load_trips, options, png_header, tripped};
use crate::adapters::secondary::engine::html_scan::scan_html;
use crate::adapters::secondary::engine::{
    EngineDocument, EngineError, EngineOptions, LimitKind, Limits, LoadError,
};

/// A hang guard, not a performance claim: no assertion in this suite is made on elapsed time
/// except that a case which should take milliseconds has not hung. A refusal costs the
/// scan, which stops at the first crossing, so a case that takes a minute has stopped
/// scanning and started building a tree. The bound is far above the real cost (under a
/// second in a debug build) so a loaded machine cannot trip it. Whether the scan is cheap is
/// shown by what it refused and by `tests/hardening_memory.rs`, which counts what it allocated.
const BUDGET: Duration = Duration::from_secs(60);

/// The same hang guard for the scan of a megabyte of hostile syntax.
const SCAN_BUDGET: Duration = Duration::from_secs(60);

/// Loading the whole corpus must finish inside this. A megabyte of garbage that the scan
/// accepts goes on to Blitz's parser, and a debug build parses that far slower than a release
/// one. Like the others this is a hang guard over the whole corpus.
const LOAD_BUDGET: Duration = Duration::from_secs(180);

fn timed<T>(f: impl FnOnce() -> T) -> T {
    timed_with(BUDGET, f)
}

fn timed_with<T>(budget: Duration, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = f();
    assert!(
        start.elapsed() < budget,
        "hang guard: took {:?}",
        start.elapsed()
    );
    out
}

#[test]
fn hardening_hostile_deep_nesting() {
    let default = Limits::default();
    for html in [
        "<div>".repeat(10_000),
        "<span><b>".repeat(5_000),
        "<div id=a>text</div><div>".to_owned() + &"<section>".repeat(20_000),
        "<table><tr><td>".repeat(3_000),
        format!("{}x{}", "<div>".repeat(10_000), "</div>".repeat(10_000)),
        "<svg><g>".repeat(10_000),
    ] {
        assert_eq!(timed(|| tripped(&html, default)), Some(LimitKind::DomDepth));
    }
}

#[test]
fn hardening_hostile_deep_nesting_at_the_default_limit() {
    // The default allows 128 levels counting html and body. 126 divs is the deepest page.
    assert_eq!(tripped(&"<div>".repeat(126), Limits::default()), None);
    assert_eq!(
        tripped(&"<div>".repeat(127), Limits::default()),
        Some(LimitKind::DomDepth)
    );
}

#[test]
fn hardening_hostile_node_bomb() {
    assert_eq!(
        timed(|| tripped(&"<i></i>".repeat(150_000), Limits::default())),
        Some(LimitKind::NodeCount)
    );
    assert_eq!(
        timed(|| tripped(&"a<!-- -->".repeat(100_000), Limits::default())),
        Some(LimitKind::NodeCount)
    );
    assert_eq!(
        timed(|| tripped(&"<br>".repeat(300_000), Limits::default())),
        Some(LimitKind::NodeCount)
    );
}

#[test]
fn hardening_hostile_attribute_bomb() {
    let many = each(20_000, |i| format!(" a{i}"));
    assert_eq!(
        tripped(&format!("<div{many}>"), Limits::default()),
        Some(LimitKind::AttributeCount)
    );
    let valued = each(20_000, |i| format!(" a{i}='v'"));
    assert_eq!(
        tripped(&format!("<p{valued}>"), Limits::default()),
        Some(LimitKind::AttributeCount)
    );
    // Duplicate names are separate attributes to the tokenizer, and the cap counts them.
    assert_eq!(
        tripped(&format!("<p{}>", " a=1".repeat(5_000)), Limits::default()),
        Some(LimitKind::AttributeCount)
    );
}

#[test]
fn hardening_hostile_input_that_is_only_syntax() {
    let size = 1 << 20;
    let corpus = [
        "<".repeat(size),
        "<a ".repeat(size / 3),
        "<!--".repeat(size / 4),
        "&".repeat(size),
        "<style>".repeat(size / 7),
        "<a b=\"".repeat(size / 6),
        "</".repeat(size / 2),
    ];
    for html in &corpus {
        // The scan is the engine's own work and must stay cheap. It stops at the first
        // crossing, so a megabyte of hostile syntax costs it a fraction of a second.
        timed_with(SCAN_BUDGET, || {
            let _ = scan_html(html, &Limits::default(), &base());
        });
    }

    // Whatever these do, they finish and never panic. They may parse or trip a limit. The
    // bound covers the whole corpus because a megabyte the scan accepts goes on to the
    // engine's parser, whose debug-build cost is not the engine's to promise.
    timed_with(LOAD_BUDGET, || {
        for html in &corpus {
            let result = EngineDocument::from_html(html, EngineOptions::default());
            assert!(
                matches!(
                    result,
                    Ok(_)
                        | Err(EngineError::LimitExceeded {
                            limit: _,
                            observed: _,
                            max: _
                        })
                ),
                "{:?}",
                result.err()
            );
        }
    });
}

#[test]
fn hardening_hostile_iframe_srcdoc_cannot_hide_nodes_or_depth() {
    let inner: String = "&lt;i&gt;&lt;/i&gt;".repeat(150_000);
    assert_eq!(
        timed(|| tripped(
            &format!("<iframe srcdoc='{inner}'></iframe>"),
            Limits::default()
        )),
        Some(LimitKind::NodeCount)
    );
    let deep = "&lt;div&gt;".repeat(10_000);
    assert_eq!(
        tripped(
            &format!("<iframe srcdoc='{deep}'></iframe>"),
            Limits::default()
        ),
        Some(LimitKind::DomDepth)
    );
}

#[test]
fn hardening_hostile_iframe_src_pages_are_scanned_as_they_load() {
    let page = "<div>".repeat(5_000).into_bytes();
    let loader = MapLoader::new([("/inner.html", page)]);
    let doc = EngineDocument::from_html(
        "<iframe src=inner.html></iframe>",
        options(&loader, Limits::default()),
    )
    .expect("parses");
    assert_eq!(load_trips(&doc), [LimitKind::DomDepth]);
}

#[test]
fn hardening_hostile_selector_bombs() {
    let default = Limits::default();
    let chain = format!("{}{{}}", "a ".repeat(20_000));
    let combinators = format!("{}{{}}", "a>".repeat(20_000));
    let nested_is = format!("{}a{}{{}}", ":is(".repeat(20_000), ")".repeat(20_000));
    let attrs = format!("a{}{{}}", "[x=y]".repeat(20_000));
    let classes = format!("{}{{}}", ".c".repeat(20_000));
    let mut doc = EngineDocument::from_html("<p>", EngineOptions::default()).expect("parses");
    for css in [&chain, &combinators, &nested_is, &attrs, &classes] {
        let error = timed(|| doc.add_stylesheet(css)).expect_err("selector bomb");
        assert!(
            matches!(
                error,
                EngineError::LimitExceeded {
                    limit: LimitKind::SelectorComplexity,
                    observed: _,
                    max: _
                }
            ),
            "{error:?}"
        );
    }
    assert_eq!(
        tripped(&format!("<style>{chain}</style>"), default),
        Some(LimitKind::SelectorComplexity)
    );
}

#[test]
fn hardening_hostile_css_nesting_and_rule_bombs() {
    let mut doc = EngineDocument::from_html("<p>", EngineOptions::default()).expect("parses");
    let deep = "a{".repeat(5_000);
    assert!(matches!(
        doc.add_stylesheet(&deep),
        Err(EngineError::LimitExceeded {
            limit: LimitKind::CssNestingDepth,
            observed: _,
            max: _
        })
    ));
    let many = "a{}".repeat(60_000);
    assert!(matches!(
        doc.add_stylesheet(&many),
        Err(EngineError::LimitExceeded {
            limit: LimitKind::CssRules,
            observed: _,
            max: _
        })
    ));
    let big = " ".repeat(2 * 1024 * 1024);
    assert!(matches!(
        doc.add_stylesheet(&big),
        Err(EngineError::LimitExceeded {
            limit: LimitKind::StylesheetBytes,
            observed: _,
            max: _
        })
    ));
}

#[test]
fn hardening_hostile_recursive_and_mutual_imports() {
    let html = "<head><link rel=stylesheet href=a.css></head>";
    let loader = MapLoader::new([
        ("/a.css", b"@import 'b.css'; a{}".to_vec()),
        ("/b.css", b"@import 'a.css'; b{}".to_vec()),
    ]);
    let doc = EngineDocument::from_html(html, options(&loader, Limits::default())).expect("parses");
    assert_eq!(load_trips(&doc), [LimitKind::ImportDepth]);
    assert!(loader.calls() <= 5, "{} loads", loader.calls());
}

#[test]
fn hardening_hostile_import_fan_out_is_bounded_by_the_request_budget() {
    // One sheet importing 256 others, each importing 256 more: 65 000 requests if unchecked.
    let fan = |prefix: &str| -> String { each(256, |i| format!("@import url({prefix}{i}.css);")) };
    let mut files = vec![("/root.css".to_owned(), fan("l1-").into_bytes())];
    for i in 0..256 {
        files.push((
            format!("/l1-{i}.css"),
            fan(&format!("l2-{i}-")).into_bytes(),
        ));
    }
    let loader = MapLoader::new(files);
    let html = "<head><link rel=stylesheet href=root.css></head>";
    let doc = EngineDocument::from_html(html, options(&loader, Limits::default())).expect("parses");
    // The request budget stops the loader at 512 calls. The refusals past that point are
    // counted in the error log's overflow marker, because the 256 NotFound errors from before
    // the budget ran out already filled the list.
    assert_eq!(loader.calls(), 512);
    let errors = doc.take_resource_errors();
    assert!(
        matches!(errors.last(), Some(LoadError::Overflow { dropped }) if *dropped > 100),
        "{:?}",
        errors.last()
    );
}

#[test]
fn hardening_hostile_enormous_images() {
    let loader = MapLoader::new([
        ("/huge.png", png_header(100_000, 100_000)),
        ("/wide.png", png_header(u32::MAX, 1)),
        ("/max.png", png_header(u32::MAX, u32::MAX)),
    ]);
    let doc = EngineDocument::from_html(
        "<img src=huge.png><img src=wide.png><img src=max.png>",
        options(&loader, Limits::default()),
    )
    .expect("parses");
    assert_eq!(load_trips(&doc), [LimitKind::ImagePixels; 3]);
}

#[test]
fn hardening_hostile_many_large_images_hit_the_total_pixel_budget() {
    // Each is exactly at the per-image limit, so none is refused alone.
    let files = (0..20).map(|i| (format!("/{i}.png"), png_header(4096, 4096)));
    let loader = MapLoader::new(files);
    let imgs = each(20, |i| format!("<img src={i}.png>"));
    let doc =
        EngineDocument::from_html(&imgs, options(&loader, Limits::default())).expect("parses");
    let trips = load_trips(&doc);
    assert_eq!(
        trips.len(),
        16,
        "four fit in 64M pixels, the other sixteen do not: {trips:?}"
    );
    assert!(trips.iter().all(|t| *t == LimitKind::TotalImagePixels));
}

#[test]
fn hardening_hostile_font_bombs() {
    let mut woff2 = b"wOF2".to_vec();
    woff2.resize(16, 0);
    woff2.extend_from_slice(&u32::MAX.to_be_bytes());
    woff2.resize(48, 0);
    let big = {
        let mut v = vec![0, 1, 0, 0];
        v.resize(9 * 1024 * 1024, 0);
        v
    };
    let loader = MapLoader::new([("/bomb.woff2", woff2), ("/big.ttf", big)]);
    let html = "<style>@font-face{font-family:A;src:url(bomb.woff2)}@font-face{font-family:B;src:url(big.ttf)}p{font-family:A,B}</style><p>x";
    let doc = EngineDocument::from_html(html, options(&loader, Limits::default())).expect("parses");
    let trips = load_trips(&doc);
    assert!(trips.contains(&LimitKind::FontBytes), "{trips:?}");
}

#[test]
fn hardening_hostile_data_url_bombs() {
    let huge = format!("data:text/css;base64,{}", "QQ==".repeat(500_000));
    let html = format!("<link rel=stylesheet href='{huge}'><img src='{huge}'>");
    let doc = EngineDocument::from_html(&html, EngineOptions::default()).expect("parses");
    assert_eq!(
        load_trips(&doc),
        [LimitKind::DataUrlBytes],
        "refused, one error for the one URL"
    );
}

#[test]
fn hardening_hostile_a_url_in_foreign_content_does_not_panic_the_parser() {
    // The `xmp` sits in foreign content, where the parser reads markup and not text, so the
    // `img` is an element and Blitz resolves the URL in it. The scan sees it and refuses
    // it, so the document loads with the URL reported rather than the engine panicking.
    let html = "<div><math></div <foreignObject><svg><g></math><xmp><img src='http://['>";
    let doc = EngineDocument::from_html(html, EngineOptions::default()).expect("loads");
    let errors = doc.take_resource_errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
}

#[test]
fn hardening_hostile_a_resource_that_lies_about_nothing_is_still_bounded() {
    // 9 MiB of one stylesheet: over the 8 MiB resource cap before anything reads it.
    let loader = MapLoader::new([("/big.css", vec![b' '; 9 * 1024 * 1024])]);
    let html = "<head><link rel=stylesheet href=big.css></head>";
    let doc = EngineDocument::from_html(html, options(&loader, Limits::default())).expect("parses");
    assert_eq!(load_trips(&doc), [LimitKind::ResourceBytes]);
}
