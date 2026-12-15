//! Font metadata on resources and synthesis on glyph runs, with fonts built in code.

use std::sync::LazyLock;

use crate::adapters::secondary::engine::{EmbeddedLoader, EngineDocument, EngineOptions};
use crate::adapters::secondary::test_font::{fvar_weight, ttf, ttf_with};
use crate::domain::build_report::{DiagnosticKind, DisplayListBuild};
use crate::domain::font::{FontStyle, FontTag, FontVariation};
use crate::domain::item::DisplayItem;
use crate::domain::text::GlyphRunItem;

static REGULAR: LazyLock<Vec<u8>> = LazyLock::new(|| ttf("Test Sans", 400, false));
static BOLD: LazyLock<Vec<u8>> = LazyLock::new(|| ttf("Test Sans", 700, false));
static ITALIC: LazyLock<Vec<u8>> = LazyLock::new(|| ttf("Test Sans", 400, true));
static VARIABLE: LazyLock<Vec<u8>> =
    LazyLock::new(|| ttf_with("Test Var", 400, false, vec![(b"fvar", fvar_weight())]));
static COLOUR: LazyLock<Vec<u8>> =
    LazyLock::new(|| ttf_with("Test Colour", 400, false, vec![(b"sbix", vec![0; 8])]));

fn build(html: &str) -> DisplayListBuild {
    let options = EngineOptions::default()
        .with_base_url("embedded://app/index.html")
        .with_loader(EmbeddedLoader::new([
            ("/regular.ttf", REGULAR.as_slice()),
            ("/bold.ttf", BOLD.as_slice()),
            ("/italic.ttf", ITALIC.as_slice()),
            ("/var.ttf", VARIABLE.as_slice()),
            ("/colour.ttf", COLOUR.as_slice()),
        ]));
    let mut doc = EngineDocument::from_html(html, options).expect("parses");
    doc.resolve(0.0).expect("resolves");
    doc.resolve(0.1).expect("resolves again, so fonts are in");
    super::support::flat(doc.build_display_list().expect("builds"))
}

fn runs(b: &DisplayListBuild) -> Vec<&GlyphRunItem> {
    b.list
        .items()
        .iter()
        .filter_map(|i| match i {
            DisplayItem::GlyphRun(r) => Some(r),
            _ => None,
        })
        .collect()
}

fn has(b: &DisplayListBuild, kind: DiagnosticKind) -> bool {
    b.diagnostics.iter().any(|d| d.kind == kind)
}

#[test]
fn a_face_without_bold_or_italic_asks_the_backend_to_synthesize_them() {
    let b = build(
        "<style>@font-face{font-family:T;src:url(regular.ttf)}\
         p{font-family:T;font-weight:700;font-style:italic;margin:0}</style><body><p>Hi</p></body>",
    );
    let run = runs(&b)[0];
    assert!(run.synthesis.embolden, "{:?}", run.synthesis);
    assert!(run.synthesis.skew_degrees.is_some_and(|d| d > 0.0));
    assert!(run.variations.is_empty());
    assert!(!has(&b, DiagnosticKind::FontSynthesisDropped));
    let font = b.resources.font(run.font).expect("font");
    assert_eq!(font.family_name.as_deref(), Some("Test Sans"));
    assert_eq!((font.weight, font.style), (400, FontStyle::Normal));
}

#[test]
fn real_bold_and_italic_faces_are_chosen_without_synthesis() {
    let b = build(
        "<style>@font-face{font-family:T;src:url(regular.ttf)}\
         @font-face{font-family:T;font-weight:700;src:url(bold.ttf)}\
         @font-face{font-family:T;font-style:italic;src:url(italic.ttf)}\
         p{font-family:T;margin:0}</style>\
         <body><p>a<b>b</b><i>c</i></p></body>",
    );
    let seen: Vec<_> = runs(&b)
        .into_iter()
        .map(|r| {
            let f = b.resources.font(r.font).expect("font");
            (f.weight, f.style, r.synthesis.is_none())
        })
        .collect();
    assert_eq!(
        seen,
        [
            (400, FontStyle::Normal, true),
            (700, FontStyle::Normal, true),
            (400, FontStyle::Italic, true)
        ]
    );
}

#[test]
fn a_variable_font_run_carries_the_axis_values_it_was_shaped_with() {
    let b = build(
        "<style>@font-face{font-family:V;font-weight:100 900;src:url(var.ttf)}\
         p{font-family:V;font-weight:700;margin:0}</style><body><p>Hi</p></body>",
    );
    let run = runs(&b)[0];
    assert_eq!(
        run.variations.as_ref(),
        [FontVariation {
            tag: FontTag::WEIGHT,
            value: 700.0
        }]
    );
    assert!(!has(&b, DiagnosticKind::FontSynthesisDropped));
    let font = b.resources.font(run.font).expect("font");
    assert_eq!(
        font.variations,
        [FontVariation {
            tag: FontTag::WEIGHT,
            value: 400.0
        }]
    );
}

#[test]
fn a_font_with_colour_glyph_tables_is_flagged() {
    let b = build(
        "<style>@font-face{font-family:C;src:url(colour.ttf)}\
         p{font-family:C;margin:0}</style><body><p>Hi</p></body>",
    );
    let run = runs(&b)[0];
    assert!(b.resources.font(run.font).expect("font").is_color);
    let plain = build(
        "<style>@font-face{font-family:T;src:url(regular.ttf)}\
         p{font-family:T;margin:0}</style><body><p>Hi</p></body>",
    );
    let run = runs(&plain)[0];
    assert!(!plain.resources.font(run.font).expect("font").is_color);
}

#[test]
fn runs_of_one_font_and_one_weight_share_their_variation_list() {
    let b = build(
        "<style>@font-face{font-family:V;font-weight:100 900;src:url(var.ttf)}\
         p{font-family:V;font-weight:700;margin:0;width:20px}</style>\
         <body><p>aa bb cc dd ee ff</p></body>",
    );
    let runs = runs(&b);
    assert!(runs.len() > 1);
    assert!(
        runs.windows(2)
            .all(|w| std::sync::Arc::ptr_eq(&w[0].variations, &w[1].variations))
    );
}

#[test]
fn the_generated_font_parses_and_reports_its_facts() {
    use crate::adapters::secondary::engine::display_list::font_meta;
    use crate::domain::font::FontStyle;

    let bytes = ttf("Sparklemotion Test", 700, true);
    let facts = font_meta::read(&bytes, 0);
    assert_eq!(
        facts.metadata.family_name.as_deref(),
        Some("Sparklemotion Test")
    );
    assert_eq!(facts.metadata.weight, 700);
    assert_eq!(facts.metadata.style, FontStyle::Italic);
    assert!(!facts.metadata.is_color);
    assert_eq!(facts.metadata.variations.len(), 0);
    let upright = font_meta::read(&ttf("Sparklemotion Test", 400, false), 0);
    assert_eq!(upright.metadata.style, FontStyle::Normal);
    assert_eq!(upright.metadata.weight, 400);
}
