//! CSS lengths too large for float layout. Parley aborts while it breaks a line when the
//! advance it computes does not fit, so the numbers are clamped before they reach it.

use crate::adapters::secondary::engine::css_lengths::clamp_css_text;
use crate::adapters::secondary::engine::{EngineDocument, EngineOptions};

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
        clamp_css_text("/* padding:1e39px */ a{color:red}"),
        "/* padding:1e39px */ a{color:red}"
    );
}

#[test]
fn hardening_length_a_number_in_a_string_is_not_clamped() {
    assert_eq!(
        clamp_css_text("a::after{content:'1e39px'}"),
        "a::after{content:'1e39px'}"
    );
}

#[test]
fn hardening_length_a_number_in_a_url_is_not_clamped() {
    assert_eq!(
        clamp_css_text("a{background:url(1e39px)}"),
        "a{background:url(1e39px)}"
    );
    assert_eq!(
        clamp_css_text("a{background:url('1e39px')}"),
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
        let clamped = clamp_css_text(css);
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
