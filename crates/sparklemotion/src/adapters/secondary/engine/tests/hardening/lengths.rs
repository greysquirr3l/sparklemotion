//! CSS lengths too large for float layout. Parley aborts while it breaks a line when the
//! advance it computes does not fit, so the numbers are clamped before they reach it.

use crate::adapters::secondary::engine::css_lengths::clamp_css_text as clamp_checked;
use crate::adapters::secondary::engine::{EngineDocument, EngineOptions};

fn clamp_css_text_ok(css: &str) -> String {
    clamp_checked(css).expect("the text nests shallowly")
}

/// Parses and resolves a document, then returns the computed padding of `#a` in pixels.
fn padding_of(html: &str) -> f32 {
    let mut doc = EngineDocument::from_html(html, EngineOptions::default()).expect("parses");
    doc.resolve(0.0).expect("resolves");
    let node = doc.element_by_id("a").expect("element exists");
    doc.computed_style(node, "padding-top")
        .expect("computed")
        .trim_end_matches("px")
        .parse::<f32>()
        .unwrap_or(f32::NAN)
}

#[test]
fn hardening_length_an_over_large_padding_in_an_inline_style_is_clamped() {
    let padding = padding_of("<body><p id=a style='padding:1e39px'>x</p></body>");
    assert!(padding.is_finite(), "the padding is finite: {padding}");
    assert!(
        padding <= 33_554_428.0,
        "the padding is within the clamp: {padding}"
    );
}

#[test]
fn hardening_length_an_over_large_padding_in_a_style_element_is_clamped() {
    let padding = padding_of("<style>p{padding:1e39px}</style><body><p id=a>x</p></body>");
    assert!(padding.is_finite(), "the padding is finite: {padding}");
    assert!(
        padding <= 33_554_428.0,
        "the padding is within the clamp: {padding}"
    );
}

#[test]
fn hardening_length_an_over_large_padding_in_a_class_rule_is_clamped() {
    let padding = padding_of("<style>.x{padding:1e39px}</style><body><p id=a class=x>x</p></body>");
    assert!(padding.is_finite(), "the padding is finite: {padding}");
    assert!(
        padding <= 33_554_428.0,
        "the padding is within the clamp: {padding}"
    );
}

#[test]
fn hardening_length_a_legal_padding_is_untouched() {
    let padding = padding_of("<body><p id=a style='padding:10px'>x</p></body>");
    assert_eq!(padding, 10.0);
}

#[test]
fn hardening_length_a_large_but_legal_padding_is_untouched() {
    let padding = padding_of("<body><p id=a style='padding:1000px'>x</p></body>");
    assert_eq!(padding, 1000.0);
}

#[test]
fn hardening_length_a_number_in_a_comment_is_not_clamped() {
    assert_eq!(
        clamp_css_text_ok("/* padding:1e39px */ a{color:red}"),
        "/* padding:1e39px */ a{color:red}"
    );
}

#[test]
fn hardening_length_a_number_in_a_string_is_not_clamped() {
    assert_eq!(
        clamp_css_text_ok("a::after{content:'1e39px'}"),
        "a::after{content:'1e39px'}"
    );
}

#[test]
fn hardening_length_a_number_in_a_url_is_not_clamped() {
    assert_eq!(
        clamp_css_text_ok("a{background:url(1e39px)}"),
        "a{background:url(1e39px)}"
    );
    assert_eq!(
        clamp_css_text_ok("a{background:url('1e39px')}"),
        "a{background:url('1e39px')}"
    );
}

#[test]
fn hardening_length_an_over_large_number_is_clamped_wherever_it_appears() {
    for css in [
        "a{width:1e39px}",
        "a{width:3.4e38px}",
        "a{width:1e400px}",
        "a{margin:-1e39px}",
        "a{padding:1.5e39px}",
    ] {
        let clamped = clamp_css_text_ok(css);
        assert!(
            !clamped.contains("e39") && !clamped.contains("e38") && !clamped.contains("e400"),
            "the number was clamped: {clamped}"
        );
    }
}

#[test]
fn hardening_length_a_stylesheet_with_an_over_large_number_still_renders() {
    let mut doc = EngineDocument::from_html(
        "<style>a{padding:1e39px}b{width:1e400px}</style><body><p id=a>x</p></body>",
        EngineOptions::default(),
    )
    .expect("parses");
    doc.resolve(0.0).expect("resolves");
}

/// Every unit at the largest number its bound allows must lay out. The units are the ones
/// whose bound differs, and the properties are the ones that widen or narrow a box.
#[test]
fn hardening_length_every_unit_at_its_bound_resolves() {
    use crate::adapters::secondary::engine::css_tokens::bound_for;
    crate::adapters::secondary::engine::silence_contained_panics();
    let units = [
        "", "px", "Q", "pt", "mm", "in", "cm", "pc", "em", "rem", "ex", "ch", "cap", "ic", "lh",
        "rlh", "vw", "vh", "vmin", "vmax", "svh", "dvw", "lvi", "cqw", "%",
    ];
    for unit in units {
        let number = bound_for(unit).text;
        for declaration in [
            format!("padding:{number}{unit}"),
            format!("margin-left:-{number}{unit}"),
            format!("margin-right:-{number}{unit}"),
            format!("width:{number}{unit}"),
            format!("text-indent:-{number}{unit}"),
        ] {
            let html =
                format!("<style>p{{{declaration}}}</style><div><p>a b c d e f g h i</p></div>");
            let mut doc =
                EngineDocument::from_html(&html, EngineOptions::default()).expect("parses");
            doc.resolve(0.0)
                .unwrap_or_else(|e| panic!("{declaration}: {e}"));
        }
    }
}

/// An integer on `z-index` and `order` is not a length: Stylo reads it as an `i32` and
/// saturates, so it passes through as written and the page still lays out.
#[test]
fn hardening_length_big_integers_on_z_index_and_order_lay_out() {
    let html = "<style>.f{display:flex}.x{z-index:2147483647;order:2147483647;position:relative}\
        .y{z-index:-2147483648;order:-2147483648;position:relative}\
        .z{z-index:99999999999999;order:99999999999999;position:relative}\
        .w{z-index:1e30;order:1e30}</style>\
        <div class=f><p class=x>a b c</p><p class=y>d e f</p><p class=z>g h i</p><p class=w>j k</p></div>";
    let mut doc = EngineDocument::from_html(html, EngineOptions::default()).expect("parses");
    doc.resolve(0.0).expect("resolves");
    let style = doc
        .query_selector("style")
        .expect("query")
        .expect("a style element");
    let text = doc.text_content(style).expect("text");
    assert!(
        text.contains("z-index:2147483647;order:2147483647"),
        "{text}"
    );
    assert!(
        text.contains("z-index:-2147483648;order:-2147483648"),
        "{text}"
    );
    assert!(
        text.contains("z-index:99999999999999;order:99999999999999"),
        "{text}"
    );
    // A float is not an integer there, so it is clamped like any number.
    assert!(text.contains("z-index:2097152;order:2097152"), "{text}");
}
