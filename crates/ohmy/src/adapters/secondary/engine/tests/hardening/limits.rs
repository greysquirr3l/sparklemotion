//! Each limit with one case just under and one just over, through a real document.

use super::support::{
    MapLoader, each, fake_font, load_trips, options, padded_css, png_header, tripped,
};
use crate::adapters::secondary::engine::dom_check::tree_stats;
use crate::adapters::secondary::engine::{
    EngineDocument, EngineError, EngineOptions, LimitKind, Limits, LoadError,
};

fn with(kind: LimitKind, value: usize) -> Limits {
    Limits::default().with_limit(kind, value)
}

#[test]
fn hardening_limits_defaults_are_the_documented_values() {
    let d = Limits::default();
    let expected = [
        (LimitKind::HtmlBytes, 4 * 1024 * 1024),
        (LimitKind::DomDepth, 128),
        (LimitKind::NodeCount, 20_000),
        (LimitKind::AttributeCount, 128),
        (LimitKind::StylesheetBytes, 1024 * 1024),
        (LimitKind::InlineStyleBytes, 64 * 1024),
        (LimitKind::TableColumns, 1000),
        (LimitKind::SelectorComplexity, 512),
        (LimitKind::ImportDepth, 4),
        (LimitKind::ImagePixels, 16_777_216),
        (LimitKind::TotalImagePixels, 67_108_864),
        (LimitKind::FontBytes, 8 * 1024 * 1024),
        (LimitKind::ResourceBytes, 8 * 1024 * 1024),
        (LimitKind::TotalResourceBytes, 64 * 1024 * 1024),
        (LimitKind::ResourceRequests, 512),
        (LimitKind::DataUrlBytes, 64 * 1024),
        (LimitKind::CssInputBytes, 4 * 1024 * 1024),
        (LimitKind::CssNestingDepth, 32),
        (LimitKind::CssRules, 50_000),
        (LimitKind::CssRewrites, 100_000),
        (LimitKind::SelectorWork, 2_400_000_000),
        (LimitKind::DisplayItems, 1_000_000),
        (LimitKind::DisplayPayload, 4_000_000),
    ];
    assert_eq!(
        expected.len(),
        LimitKind::ALL.len(),
        "every limit is listed"
    );
    for (kind, value) in expected {
        assert_eq!(d.get(kind), value, "{kind}");
    }
    assert_eq!(d.max_recorded_errors, 256);
    assert!(Limits::unlimited().get(LimitKind::NodeCount) > d.get(LimitKind::NodeCount));
}

#[test]
fn hardening_limit_html_bytes() {
    let limits = with(LimitKind::HtmlBytes, 20);
    assert_eq!(tripped(&"x".repeat(20), limits), None);
    assert_eq!(tripped(&"x".repeat(21), limits), Some(LimitKind::HtmlBytes));
}

#[test]
fn hardening_limit_dom_depth_is_enforced_before_and_after_the_parse() {
    let limits = with(LimitKind::DomDepth, 20);
    let divs = |n: usize| "<div>".repeat(n);
    assert_eq!(tripped(&divs(18), limits), None);
    assert_eq!(tripped(&divs(19), limits), Some(LimitKind::DomDepth));
    // The scan counts one level per nested table, the parser builds four (table, tbody, tr,
    // td), so only the check on the finished tree can see this one.
    let tables = |n: usize| "<table><tr><td>".repeat(n);
    assert_eq!(tripped(&tables(4), limits), None, "2 + 4 * 4 = 18 deep");
    assert_eq!(
        tripped(&tables(5), limits),
        Some(LimitKind::DomDepth),
        "22 deep"
    );
}

#[test]
fn hardening_limit_node_count_matches_the_tree_exactly() {
    let html = "<span></span>".repeat(25);
    let parsed = EngineDocument::from_html(&html, EngineOptions::default()).expect("parses");
    let nodes = tree_stats(&parsed.doc).nodes;
    assert_eq!(tripped(&html, with(LimitKind::NodeCount, nodes)), None);
    assert_eq!(
        tripped(&html, with(LimitKind::NodeCount, nodes - 1)),
        Some(LimitKind::NodeCount)
    );
}

#[test]
fn hardening_limit_attribute_count() {
    let tag = |n: usize| {
        let attrs = each(n, |i| format!(" a{i}=x"));
        format!("<p{attrs}>")
    };
    let limits = with(LimitKind::AttributeCount, 10);
    assert_eq!(tripped(&tag(10), limits), None);
    assert_eq!(tripped(&tag(11), limits), Some(LimitKind::AttributeCount));
}

#[test]
fn hardening_limit_table_columns() {
    // A row of cells, each one column wide.
    let row = |n: usize| {
        format!(
            "<table><tr>{}<td>x</td></tr></table>",
            "<td>y</td>".repeat(n)
        )
    };
    let limits = with(LimitKind::TableColumns, 10);
    assert_eq!(tripped(&row(9), limits), None, "9 columns");
    assert_eq!(
        tripped(&row(10), limits),
        Some(LimitKind::TableColumns),
        "10 columns"
    );
}

#[test]
fn hardening_limit_table_columns_counts_the_colspan_of_a_cell() {
    let limits = with(LimitKind::TableColumns, 10);
    let wide = "<table><tr><td colspan=9>x</td></tr></table>";
    assert_eq!(tripped(wide, limits), None, "9 columns");
    let too_wide = "<table><tr><td colspan=11>x</td></tr></table>";
    assert_eq!(
        tripped(too_wide, limits),
        Some(LimitKind::TableColumns),
        "11 columns"
    );
}

#[test]
fn hardening_limit_table_columns_stops_the_overflow_that_blitz_cannot_lay_out() {
    // Blitz lays a table out with a `u16` column counter, so a row wider than 65535
    // overflows it and aborts the process. Both of these are inside the node limit, so
    // only the column limit stops them.
    let limits = Limits::default();
    let many_cells = format!(
        "<table><tr>{}<td>x</td></tr></table>",
        "<td>y</td>".repeat(70_000)
    );
    assert_eq!(
        tripped(&many_cells, limits),
        Some(LimitKind::TableColumns),
        "70 000 cells in one row"
    );
    let wide = "<table><tr><td colspan=60000>x</td></tr></table>";
    assert_eq!(
        tripped(wide, limits),
        Some(LimitKind::TableColumns),
        "a colspan of 60 000"
    );
}

#[test]
fn hardening_limit_table_columns_counts_a_colspan_that_is_not_a_number_as_one() {
    let limits = with(LimitKind::TableColumns, 10);
    let odd = "<table><tr><td colspan=abc>x</td></tr></table>";
    assert_eq!(tripped(odd, limits), None, "one column");
}

#[test]
fn hardening_limit_table_columns_does_not_break_an_ordinary_table() {
    let limits = with(LimitKind::TableColumns, 10);
    let html = "<table><tr><td colspan=2>x</td><td>y</td></tr></table>";
    assert_eq!(tripped(html, limits), None);
    let mut doc = EngineDocument::from_html(html, EngineOptions::default().with_limits(limits))
        .expect("parses");
    doc.resolve(0.0).expect("resolves");
    let cells = doc.element_by_id("c").is_none();
    assert!(cells, "the table laid out");
}

#[test]
fn hardening_limit_stylesheet_bytes_for_added_inline_and_linked_sheets() {
    let limits = with(LimitKind::StylesheetBytes, 64);
    let mut doc = EngineDocument::from_html("<p>", EngineOptions::default().with_limits(limits))
        .expect("parses");
    assert!(doc.add_stylesheet(&padded_css(64)).is_ok());
    assert!(matches!(
        doc.add_stylesheet(&padded_css(65)),
        Err(EngineError::LimitExceeded {
            limit: LimitKind::StylesheetBytes,
            observed: 65,
            max: 64
        })
    ));

    let inline = |len: usize| format!("<style>{}</style>", padded_css(len));
    assert_eq!(tripped(&inline(64), limits), None);
    assert_eq!(
        tripped(&inline(65), limits),
        Some(LimitKind::StylesheetBytes)
    );

    let linked = |len: usize| {
        let loader = MapLoader::new([("/a.css", padded_css(len).into_bytes())]);
        let html = "<head><link rel=stylesheet href=a.css></head>";
        let doc = EngineDocument::from_html(html, options(&loader, limits)).expect("parses");
        load_trips(&doc)
    };
    assert_eq!(linked(64), []);
    assert_eq!(linked(65), [LimitKind::StylesheetBytes]);
}

#[test]
fn hardening_limit_selector_complexity_for_added_inline_and_linked_sheets() {
    let sheet = |names: usize| format!("{}{{}}", vec!["a"; names].join(" "));
    let limits = with(LimitKind::SelectorComplexity, 9);
    let mut doc = EngineDocument::from_html("<p>", EngineOptions::default().with_limits(limits))
        .expect("parses");
    assert!(doc.add_stylesheet(&sheet(5)).is_ok());
    assert!(matches!(
        doc.add_stylesheet(&sheet(6)),
        Err(EngineError::LimitExceeded {
            limit: LimitKind::SelectorComplexity,
            observed: _,
            max: _
        })
    ));
    assert_eq!(
        tripped(&format!("<style>{}</style>", sheet(5)), limits),
        None
    );
    assert_eq!(
        tripped(&format!("<style>{}</style>", sheet(6)), limits),
        Some(LimitKind::SelectorComplexity)
    );
    let linked = |names: usize| {
        let loader = MapLoader::new([("/a.css", sheet(names).into_bytes())]);
        let html = "<head><link rel=stylesheet href=a.css></head>";
        load_trips(&EngineDocument::from_html(html, options(&loader, limits)).expect("parses"))
    };
    assert_eq!(linked(5), []);
    assert_eq!(linked(6), [LimitKind::SelectorComplexity]);
}

#[test]
fn hardening_limit_css_nesting_and_rule_count_for_added_sheets() {
    let mut doc = EngineDocument::from_html(
        "<p>",
        EngineOptions::default()
            .with_limits(with(LimitKind::CssNestingDepth, 3).with_limit(LimitKind::CssRules, 4)),
    )
    .expect("parses");
    assert!(doc.add_stylesheet("a{b{c{}}}").is_ok());
    assert!(matches!(
        doc.add_stylesheet("a{b{c{d{}}}}"),
        Err(EngineError::LimitExceeded {
            limit: LimitKind::CssNestingDepth,
            observed: _,
            max: _
        })
    ));
    assert!(doc.add_stylesheet("a{}b{}c{}d{}").is_ok());
    assert!(matches!(
        doc.add_stylesheet("a{}b{}c{}d{}e{}"),
        Err(EngineError::LimitExceeded {
            limit: LimitKind::CssRules,
            observed: _,
            max: _
        })
    ));
}

/// A stylesheet chain `s0 -> s1 -> ... -> s{len-1}`, linked from the page as `s0`.
fn import_chain(len: usize) -> MapLoader {
    MapLoader::new((0..len).map(|i| {
        let css = if i + 1 < len {
            format!("@import url(s{}.css); a{{}}", i + 1)
        } else {
            "a{}".to_owned()
        };
        (format!("/s{i}.css"), css.into_bytes())
    }))
}

#[test]
fn hardening_limit_import_depth() {
    let html = "<head><link rel=stylesheet href=s0.css></head>";
    let run = |len: usize| {
        let loader = import_chain(len);
        let doc =
            EngineDocument::from_html(html, options(&loader, Limits::default())).expect("parses");
        (load_trips(&doc), loader.calls())
    };
    // The linked sheet is depth 0, so five sheets reach depth 4, the default limit.
    assert_eq!(run(5), (vec![], 5));
    let (trips, calls) = run(6);
    assert_eq!(trips, [LimitKind::ImportDepth]);
    assert_eq!(
        calls, 5,
        "the sixth sheet is refused before the loader is asked"
    );
}

#[test]
fn hardening_limit_import_depth_stops_a_sheet_that_imports_itself() {
    let loader = MapLoader::new([("/loop.css", b"@import url(loop.css); a{}".to_vec())]);
    let html = "<head><link rel=stylesheet href=loop.css></head>";
    let doc = EngineDocument::from_html(html, options(&loader, Limits::default())).expect("parses");
    assert_eq!(load_trips(&doc), [LimitKind::ImportDepth]);
    assert_eq!(loader.calls(), 5, "depths 0 to 4, then refused");
}

#[test]
fn hardening_limit_image_pixels() {
    let limits = with(LimitKind::ImagePixels, 100);
    let run = |w: u32, h: u32| {
        let loader = MapLoader::new([("/i.png", png_header(w, h))]);
        let doc =
            EngineDocument::from_html("<img src=i.png>", options(&loader, limits)).expect("parses");
        load_trips(&doc)
    };
    assert_eq!(run(10, 10), []);
    assert_eq!(run(10, 11), [LimitKind::ImagePixels]);
    assert_eq!(
        run(u32::MAX, u32::MAX),
        [LimitKind::ImagePixels],
        "no overflow"
    );
}

#[test]
fn hardening_limit_total_image_pixels() {
    let limits = with(LimitKind::ImagePixels, 100).with_limit(LimitKind::TotalImagePixels, 250);
    let run = |count: usize| {
        let loader = MapLoader::new((0..count).map(|i| (format!("/{i}.png"), png_header(10, 10))));
        let imgs = each(count, |i| format!("<img src={i}.png>"));
        let doc = EngineDocument::from_html(&imgs, options(&loader, limits)).expect("parses");
        load_trips(&doc)
    };
    assert_eq!(run(2), [], "200 pixels");
    assert_eq!(
        run(3),
        [LimitKind::TotalImagePixels],
        "the third takes it to 300"
    );
}

#[test]
fn hardening_limit_font_bytes() {
    let limits = with(LimitKind::FontBytes, 64);
    let run = |font: Vec<u8>| {
        let loader = MapLoader::new([("/f.ttf", font)]);
        let html = "<style>@font-face{font-family:F;src:url(f.ttf)}p{font-family:F}</style><p>x";
        load_trips(&EngineDocument::from_html(html, options(&loader, limits)).expect("parses"))
    };
    assert_eq!(run(fake_font(64)), []);
    assert_eq!(run(fake_font(65)), [LimitKind::FontBytes]);
    // A WOFF header that promises 1 GiB once decompressed is refused on the promise.
    let mut woff = b"wOF2".to_vec();
    woff.resize(16, 0);
    woff.extend_from_slice(&(1_u32 << 30).to_be_bytes());
    woff.resize(32, 0);
    assert_eq!(run(woff), [LimitKind::FontBytes]);
}

#[test]
fn hardening_limit_resource_bytes_and_total_bytes() {
    let sheet = |n: usize| padded_css(n).into_bytes();
    let one = with(LimitKind::ResourceBytes, 50);
    let run = |limits: Limits, sizes: &[usize]| {
        let loader = MapLoader::new(
            sizes
                .iter()
                .enumerate()
                .map(|(i, n)| (format!("/{i}.css"), sheet(*n))),
        );
        let links = each(sizes.len(), |i| {
            format!("<link rel=stylesheet href={i}.css>")
        });
        let doc =
            EngineDocument::from_html(&format!("<head>{links}</head>"), options(&loader, limits))
                .expect("parses");
        load_trips(&doc)
    };
    assert_eq!(run(one, &[50]), []);
    assert_eq!(run(one, &[51]), [LimitKind::ResourceBytes]);
    let total = with(LimitKind::TotalResourceBytes, 100);
    assert_eq!(run(total, &[40, 60]), []);
    assert_eq!(run(total, &[40, 61]), [LimitKind::TotalResourceBytes]);
}

#[test]
fn hardening_limit_resource_requests() {
    let limits = with(LimitKind::ResourceRequests, 3);
    let run = |count: usize| {
        let imgs = each(count, |i| format!("<img src=gone{i}.png>"));
        let loader = MapLoader::default();
        let doc = EngineDocument::from_html(&imgs, options(&loader, limits)).expect("parses");
        let trips = load_trips(&doc);
        (trips, loader.calls())
    };
    assert_eq!(run(3), (vec![], 3));
    assert_eq!(
        run(4),
        (vec![LimitKind::ResourceRequests], 3),
        "the fourth never reaches the loader"
    );
}

#[test]
fn hardening_limit_data_url_bytes() {
    let limits = with(LimitKind::DataUrlBytes, 40);
    let sheet = |len: usize| {
        let url = format!("data:text/css,{}", "a".repeat(len - "data:text/css,".len()));
        assert_eq!(url.len(), len);
        let html = format!("<head><link rel=stylesheet href='{url}'></head>");
        load_trips(
            &EngineDocument::from_html(&html, EngineOptions::default().with_limits(limits))
                .expect("parses"),
        )
    };
    assert_eq!(sheet(40), []);
    assert_eq!(sheet(41), [LimitKind::DataUrlBytes]);
}

#[test]
fn hardening_limit_error_log_size_is_configurable_and_the_loss_is_counted() {
    let limits = Limits {
        max_recorded_errors: 3,
        ..Limits::default()
    };
    let imgs = each(10, |i| format!("<img src=gone{i}.png>"));
    let loader = MapLoader::default();
    let doc = EngineDocument::from_html(&imgs, options(&loader, limits)).expect("parses");
    let errors = doc.take_resource_errors();
    assert_eq!(errors.len(), 4);
    assert_eq!(errors.last(), Some(&LoadError::Overflow { dropped: 7 }));
}

#[test]
fn hardening_limit_unlimited_lifts_the_caps() {
    let html = "<div>".repeat(300);
    assert_eq!(tripped(&html, Limits::default()), Some(LimitKind::DomDepth));
    assert_eq!(tripped(&html, Limits::unlimited()), None);
}
