//! Property tests: the builder never panics on a random document and always returns a
//! balanced list whose resources and nodes exist.

use proptest::prelude::*;

use crate::adapters::secondary::engine::tests::hardening::props::{
    css_piece, html_piece, runner, soup, tight,
};
use crate::adapters::secondary::engine::{
    EngineDocument, EngineError, EngineOptions, LimitKind, Limits,
};
use crate::domain::classifier::classify_list;
use crate::domain::item::DisplayItem;

/// Pieces that exercise painting: positioned, stacked, clipped, transformed and decorated boxes
/// in markup that nests, plus text and replaced content.
fn paint_piece() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("<div style='position:absolute;z-index:-2;left:5px;top:5px;width:30px;height:30px;background:#f00'>".to_owned()),
        Just("<div style='position:relative;z-index:3;opacity:.5;background:oklch(.7 .4 150)'>".to_owned()),
        Just("<div style='overflow:hidden;width:20px;height:20px;border-radius:50%;border:2px dotted red'>".to_owned()),
        Just("<div style='overflow:auto;height:15px'><div style='height:90px;background:linear-gradient(red,blue)'>".to_owned()),
        Just("<div style='transform:rotate(7deg) scale(1.2);filter:blur(2px) drop-shadow(1px 1px 2px #000)'>".to_owned()),
        Just("<div style='mix-blend-mode:multiply;isolation:isolate;backdrop-filter:blur(3px)'>".to_owned()),
        Just("<div style='clip-path:polygon(0 0,100% 0,50% 100%);mask-image:linear-gradient(#000,transparent)'>".to_owned()),
        Just("<div style='float:left;width:10px;height:10px;box-shadow:2px 2px 4px #000,inset 0 0 3px red'>".to_owned()),
        Just("<div style='display:flex;gap:3px'><i style='flex:1;background:conic-gradient(red,blue)'></i>".to_owned()),
        Just("<div style='display:grid;grid-template-columns:1fr 2fr'><b style='background:radial-gradient(circle,#fff,#000)'>".to_owned()),
        Just("<div style='position:fixed;bottom:0;will-change:transform;contain:paint'>".to_owned()),
        Just("<div style='background:repeating-linear-gradient(45deg,red 0 1px,blue 1px 2px) 0 0/1px 1px'>".to_owned()),
        Just("<div style='background:url(a.png) 0 0/1px 1px repeat;border-image:linear-gradient(red,blue) 1;border:3px solid'>".to_owned()),
        Just("<p style='text-shadow:1px 1px red,2px 2px blue;text-decoration:underline wavy;letter-spacing:2px'>Text ".to_owned()),
        Just("<span style='background:#0f0;text-decoration:line-through overline'>spans</span>".to_owned()),
        Just("<img src=a.png width=9 height=9 style='object-fit:cover;object-position:0 0'>".to_owned()),
        Just("<ul><li>item</li><li>two</li></ul>".to_owned()),
        Just("<input type=text value=abc><textarea>hi</textarea>".to_owned()),
        Just("<table><tr><td style='background:red;border:1px solid'>c</td></tr></table>".to_owned()),
        Just("</div>".to_owned()),
        Just("</div></div>".to_owned()),
        html_piece(),
    ]
}

fn limits(items: usize) -> Limits {
    tight()
        .with_limit(LimitKind::NodeCount, 400)
        .with_limit(LimitKind::DomDepth, 24)
        .with_limit(LimitKind::StylesheetBytes, 4_000)
        .with_limit(LimitKind::DisplayItems, items)
}

/// True when no number in the item is NaN or infinite. The item is read through its `Debug` text,
/// where Rust prints those as the whole words `NaN`, `inf` and `-inf`, so every field of every
/// item kind is covered without a walker per type.
fn all_finite(item: &DisplayItem) -> bool {
    format!("{item:?}")
        .split(|c: char| !c.is_ascii_alphanumeric())
        .all(|word| word != "NaN" && word != "inf")
}

#[test]
fn display_list_prop_random_documents_build_a_balanced_valid_list() {
    runner(48)
        .run(
            &(soup(paint_piece(), 30), soup(css_piece(), 12)),
            |(html, css)| {
                for items in [100_000, 25] {
                    let Ok(mut doc) = EngineDocument::from_html(
                        &html,
                        EngineOptions::default().with_limits(limits(items)),
                    ) else {
                        continue;
                    };
                    if doc.add_stylesheet(&css).is_err() {
                        continue;
                    }
                    doc.resolve(0.0).expect("resolve");
                    match doc.build_display_list() {
                        Ok(build) => {
                            prop_assert!(build.list.validate_resources(&build.resources).is_ok());
                            prop_assert!(build.list.items().len() <= items);
                            prop_assert_eq!(
                                classify_list(&build.list).len(),
                                build.list.items().len()
                            );
                            for item in build.list.items() {
                                prop_assert!(
                                    doc.text_content(item.node()).is_ok(),
                                    "item {item:?} names an unknown node"
                                );
                                prop_assert!(
                                    all_finite(item),
                                    "item {item:?} holds a NaN or an infinity"
                                );
                                if let DisplayItem::GlyphRun(run) = item {
                                    prop_assert!(run.size.0.is_finite() && run.size.0 >= 0.0);
                                }
                            }
                        }
                        Err(EngineError::LimitExceeded {
                            limit: LimitKind::DisplayItems,
                            observed: _,
                            max: _,
                        }) => {
                            prop_assert!(items < 100_000);
                        }
                        Err(other) => prop_assert!(false, "unexpected error {other}"),
                    }
                }
                Ok(())
            },
        )
        .expect("no case panicked");
}

#[test]
fn display_list_a_zero_item_limit_is_a_typed_error_not_a_partial_list() {
    let mut doc = EngineDocument::from_html(
        "<body><div style='background:red;width:5px;height:5px'></div></body>",
        EngineOptions::default()
            .with_limits(Limits::default().with_limit(LimitKind::DisplayItems, 0)),
    )
    .expect("parses");
    doc.resolve(0.0).expect("resolves");
    assert!(matches!(
        doc.build_display_list(),
        Err(EngineError::LimitExceeded {
            limit: LimitKind::DisplayItems,
            max: 0,
            observed: _
        })
    ));
}

#[test]
fn display_list_a_document_that_was_never_resolved_needs_a_resolve() {
    let mut doc = EngineDocument::from_html(
        "<body><div style='background:red;width:5px;height:5px'></div></body>",
        EngineOptions::default(),
    )
    .expect("parses");
    assert!(matches!(
        doc.build_display_list(),
        Err(EngineError::NeedsResolve {
            operation: "build_display_list"
        })
    ));
    doc.resolve(0.0).expect("resolves");
    assert!(doc.build_display_list().is_ok());
}

#[test]
fn display_list_the_finite_check_sees_nan_and_infinity() {
    use crate::domain::geometry::{Point, Px};
    let mut run = crate::domain::text::GlyphRunItem {
        node: crate::domain::ids::NodeId(1),
        font: crate::domain::ids::ResourceId(0),
        synthesis: crate::domain::font::FontSynthesis::NONE,
        variations: std::sync::Arc::from([]),
        size: Px(12.0),
        origin: Point::default(),
        glyphs: Vec::new(),
        color: crate::domain::color::Rgba::BLACK,
        decorations: Vec::new(),
        shadows: std::sync::Arc::from([]),
    };
    assert!(all_finite(&DisplayItem::GlyphRun(run.clone())));
    run.size = Px(f32::NAN);
    assert!(!all_finite(&DisplayItem::GlyphRun(run.clone())));
    run.size = Px(f32::NEG_INFINITY);
    assert!(!all_finite(&DisplayItem::GlyphRun(run)));
}
