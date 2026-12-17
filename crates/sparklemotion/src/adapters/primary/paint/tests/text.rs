//! Text: glyphs shaped by the engine (Blitz, Parley) painted with GPUI.
//!
//! The T04 spike proved that glyph ids shaped outside GPUI paint correctly for one font. These
//! tests check what it did not: Parley's own output against GPUI's shaping of the same text in
//! the same face, for system fonts, weights and styles, a ligature, a right-to-left script and
//! emoji, the faces registering under the family Parley reports, and painting at 1x and 2x.
//!
//! The checks that put Parley's shaping beside GPUI's are macOS-only. They name families the
//! macOS system has, and they ask both font stacks for one family by name. On Linux the two
//! stacks answer with different faces of one family (the engine asks `fontconfig` and gets
//! `DejaVu Sans`, GPUI asks `fontdb` and gets `DejaVu Sans Condensed`), so the same text is
//! shaped with different advances and the comparison measures the fonts rather than the code.

#[cfg(target_os = "macos")]
use gpui::{Font, FontFeatures, FontStyle as GpuiFontStyle, FontWeight, SharedString, TextRun, px};

use super::harness::{Scene, inked};
use crate::adapters::primary::paint::DegradedKind;
#[cfg(target_os = "macos")]
use crate::adapters::primary::paint::fonts::{FontRegistry, Instance};
use crate::adapters::secondary::engine::{EngineDocument, EngineOptions};
use crate::domain::build_report::DisplayListBuild;
#[cfg(target_os = "macos")]
use crate::domain::font::FontStyle;
#[cfg(target_os = "macos")]
use crate::domain::font::FontTag;
use crate::domain::item::DisplayItem;
use crate::domain::text::GlyphRunItem;

fn build(body: &str) -> DisplayListBuild {
    let html = format!("<html><body style=\"margin:0;background:white\">{body}</body></html>");
    let mut doc = EngineDocument::from_html(&html, EngineOptions::default()).expect("parses");
    doc.resolve(0.0).expect("resolves");
    doc.build_display_list().expect("builds")
}

fn runs(build: &DisplayListBuild) -> Vec<&GlyphRunItem> {
    build
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::GlyphRun(run) => Some(run),
            _ => None,
        })
        .collect()
}

fn paragraph(family: &str, extra: &str, text: &str) -> String {
    format!("<p style=\"margin:0;font-size:20px;font-family:'{family}';{extra}\">{text}</p>")
}

/// One glyph as GPUI shapes it: id and pen x relative to the line start.
#[cfg(target_os = "macos")]
type Shaped = Vec<(u32, f32)>;

/// Shapes `text` with GPUI in the face a run uses, and resolves the face with the painter's
/// registry, returning GPUI's glyphs and how many fonts the registry had to register.
#[cfg(target_os = "macos")]
fn gpui_shape(
    scene: &mut Scene,
    build: &DisplayListBuild,
    run: &GlyphRunItem,
    text: &str,
) -> (Shaped, u64) {
    let face = build
        .resources
        .font(run.font)
        .expect("the run's face is in the table")
        .clone();
    let handle = scene.window.into();
    let size = run.size.get();
    let text = text.to_owned();
    scene
        .cx
        .update_window(handle, move |_, window, _| {
            let mut registry = FontRegistry::default();
            let resolved = registry
                .resolve(
                    window,
                    &face,
                    Instance {
                        variations: &[],
                        size,
                    },
                )
                .expect("GPUI finds the face");
            let family = face.family_name.clone().expect("the face has a family");
            // A face found through GPUI's font fallback has no family entry of its own.
            if let Some(found) = window.text_system().get_font_for_id(resolved.id) {
                assert_eq!(
                    found.family.as_ref(),
                    family,
                    "GPUI resolved the family Parley reported"
                );
            }
            let font = Font {
                family: SharedString::from(family),
                features: FontFeatures::default(),
                fallbacks: None,
                weight: FontWeight(f32::from(face.weight)),
                style: match face.style {
                    FontStyle::Normal => GpuiFontStyle::Normal,
                    FontStyle::Italic => GpuiFontStyle::Italic,
                    FontStyle::Oblique { degrees: _ } => GpuiFontStyle::Oblique,
                },
            };
            let line = window.text_system().layout_line(
                text.as_str(),
                px(size),
                &[TextRun {
                    len: text.len(),
                    font,
                    color: gpui::black(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
                None,
            );
            let glyphs = line
                .runs
                .iter()
                .flat_map(|r| r.glyphs.iter().map(|g| (g.id.0, f32::from(g.position.x))))
                .collect();
            (glyphs, registry.registrations())
        })
        .expect("window alive")
}

#[cfg(target_os = "macos")]
fn parley(run: &GlyphRunItem) -> Shaped {
    run.glyphs.iter().map(|g| (g.id.0, g.x.get())).collect()
}

/// Parley and GPUI agree on every glyph id and on each pen position within `tolerance` pixels.
#[cfg(target_os = "macos")]
fn assert_agree(label: &str, ours: &Shaped, theirs: &Shaped, tolerance: f32) {
    let ids = |s: &Shaped| s.iter().map(|g| g.0).collect::<Vec<_>>();
    assert_eq!(ids(ours), ids(theirs), "{label}: glyph ids");
    for (a, b) in ours.iter().zip(theirs) {
        assert!(
            (a.1 - b.1).abs() <= tolerance,
            "{label}: pen x {} vs {}",
            a.1,
            b.1
        );
    }
}

#[cfg(target_os = "macos")]
fn single_run_agrees(family: &str, extra: &str, text: &str) -> GlyphRunItem {
    let built = build(&paragraph(family, extra, text));
    let found = runs(&built);
    assert_eq!(found.len(), 1, "{family}: one run for one line in one face");
    let run = found.first().copied().expect("one run").clone();
    let mut scene = Scene::new(
        Vec::new(),
        crate::domain::resources::ResourceTable::new(),
        64.0,
        64.0,
    );
    let (theirs, registrations) = gpui_shape(&mut scene, &built, &run, text);
    assert_eq!(
        registrations, 0,
        "{family}: a system face is used in place, not copied"
    );
    assert_agree(family, &parley(&run), &theirs, 0.5);
    run
}

#[test]
#[cfg(target_os = "macos")]
fn paint_parley_glyphs_match_gpui_for_system_fonts() {
    let text = "Sphinx of black quartz, judge my vow 0123";
    for family in ["Helvetica", "Times", "Georgia", "Menlo"] {
        single_run_agrees(family, "", text);
    }
}

#[test]
#[cfg(target_os = "macos")]
fn paint_parley_glyphs_match_gpui_for_weights_and_styles() {
    let text = "Bold and italic faces";
    let bold = single_run_agrees("Helvetica", "font-weight:700", text);
    assert!(bold.synthesis.is_none(), "Helvetica has a real bold face");
    let italic = single_run_agrees("Helvetica", "font-style:italic", text);
    assert!(
        italic.synthesis.is_none(),
        "Helvetica has a real oblique face"
    );
}

#[test]
#[cfg(target_os = "macos")]
fn paint_parley_glyphs_match_gpui_for_a_ligature() {
    let run = single_run_agrees("Baskerville", "", "office affine");
    assert!(
        run.glyphs.len() < "office affine".chars().count(),
        "fi and ffi became ligatures"
    );
}

/// Hoefler Text and Hoefler Text Ornaments tie on family, weight and style in two files; the
/// engine's font context must pick the text face on every build, which GPUI then matches.
#[test]
#[cfg(target_os = "macos")]
fn paint_a_family_tied_across_files_picks_the_same_face_every_build() {
    for _ in 0..4 {
        let run = single_run_agrees("Hoefler Text", "", "office affine");
        assert!(
            run.glyphs.len() < "office affine".chars().count(),
            "the text face's ligatures"
        );
    }
}

#[test]
#[cfg(target_os = "macos")]
fn paint_parley_glyphs_match_gpui_for_arabic() {
    let text = "مرحبا بالعالم";
    let built = build(&paragraph("Geeza Pro", "direction:rtl", text));
    let found = runs(&built);
    assert_eq!(found.len(), 1);
    let run = found.first().copied().expect("one run").clone();
    let mut scene = Scene::new(
        Vec::new(),
        crate::domain::resources::ResourceTable::new(),
        64.0,
        64.0,
    );
    let (theirs, _) = gpui_shape(&mut scene, &built, &run, text);
    // Both lay right-to-left text out in visual order from the left.
    let mut ours = parley(&run);
    let mut theirs = theirs;
    let offset = |s: &Shaped| s.iter().map(|g| g.1).fold(f32::INFINITY, f32::min);
    let (a, b) = (offset(&ours), offset(&theirs));
    for g in &mut ours {
        g.1 -= a;
    }
    for g in &mut theirs {
        g.1 -= b;
    }
    ours.sort_by(|x, y| x.1.total_cmp(&y.1));
    theirs.sort_by(|x, y| x.1.total_cmp(&y.1));
    // The painter draws at the engine's positions, so the ids are what must match; HarfRust
    // and CoreText place Arabic kerning and marks up to a pixel apart.
    assert_agree("Geeza Pro", &ours, &theirs, 1.0);
}

/// Arabic set in whichever installed face the engine picks. Many Arabic faces have no Latin `m`,
/// so GPUI's text system cannot load them by name; the run is then drawn from the face's
/// outlines. Either way the glyphs must draw, so the text is never left out.
#[test]
fn paint_arabic_draws_in_whichever_face_the_engine_picks() {
    let built = build(&paragraph("Geeza Pro", "color:black", "مرحبا بالعالم"));
    let covered = runs(&built)
        .iter()
        .all(|run| run.glyphs.iter().all(|g| g.id.0 != 0));
    if !covered {
        // No installed face covers Arabic on this machine; there is nothing to draw.
        return;
    }
    let mut scene = Scene::new(built.list.items().to_vec(), built.resources, 160.0, 40.0);
    let shot = scene.shot();
    assert!(
        shot.count(0.0, 0.0, 160.0, 40.0, inked) > 40,
        "the Arabic glyphs drew ink: {:?}",
        shot.report
    );
    assert!(
        !shot
            .report
            .iter()
            .any(|d| d.kind == DegradedKind::UnresolvedFont),
        "no run was left out: {:?}",
        shot.report
    );
}

#[test]
fn paint_text_renders_through_registered_faces() {
    let built = build(&paragraph("Helvetica", "color:black", "Hello"));
    let mut scene = Scene::new(built.list.items().to_vec(), built.resources, 120.0, 40.0);
    let shot = scene.shot();
    assert!(
        shot.count(0.0, 0.0, 60.0, 30.0, inked) > 40,
        "the glyphs drew ink"
    );
    assert!(shot.report.is_empty(), "{:?}", shot.report);
}

#[test]
#[cfg(target_os = "macos")]
fn paint_emoji_are_drawn_in_colour() {
    let built = build(&paragraph("Apple Color Emoji", "", "😀🎉"));
    let found = runs(&built);
    let run = found.first().copied().expect("an emoji run");
    let face = built.resources.font(run.font).expect("face");
    assert!(face.is_color, "the emoji face is flagged as colour");
    let mut scene = Scene::new(
        built.list.items().to_vec(),
        built.resources.clone(),
        80.0,
        40.0,
    );
    let shot = scene.shot();
    let colourful = |p: image::Rgba<u8>| {
        let [r, g, b, _] = p.0;
        r.max(g).max(b) - r.min(g).min(b) > 80
    };
    assert!(
        shot.count(0.0, 0.0, 80.0, 40.0, colourful) > 40,
        "saturated pixels, not a tinted mask"
    );
    assert!(shot.report.is_empty(), "{:?}", shot.report);
}

#[test]
#[cfg(target_os = "macos")]
fn paint_synthetic_bold_and_variable_axes_are_reported() {
    // Chalkduster has one regular face, so bold is synthesised; Skia is a variable font, so a
    // bold weight is an axis value. GPUI can apply neither when it paints a glyph by id.
    let synthetic = build(&paragraph("Chalkduster", "font-weight:700", "Bold"));
    let run = runs(&synthetic).first().copied().expect("a run").clone();
    assert!(
        run.synthesis.embolden,
        "Parley synthesises bold for a face without one"
    );
    let mut scene = Scene::new(
        synthetic.list.items().to_vec(),
        synthetic.resources,
        120.0,
        40.0,
    );
    let kinds: Vec<_> = scene.shot().report.iter().map(|d| d.kind).collect();
    assert!(
        kinds.contains(&DegradedKind::FontSynthesisDropped),
        "{kinds:?}"
    );

    let variable = build(&paragraph("Skia", "font-weight:700", "Bold"));
    let run = runs(&variable).first().copied().expect("a run").clone();
    assert!(
        !run.variations.is_empty(),
        "the weight is an axis value: {:?}",
        run.variations
    );
    let mut scene = Scene::new(
        variable.list.items().to_vec(),
        variable.resources,
        120.0,
        40.0,
    );
    let kinds: Vec<_> = scene.shot().report.iter().map(|d| d.kind).collect();
    assert!(
        kinds.contains(&DegradedKind::FontVariationsDropped),
        "{kinds:?}"
    );
}

#[test]
#[cfg(target_os = "macos")]
fn paint_bold_system_ui_draws_the_bold_instance() {
    // San Francisco is one variable face; Parley shapes bold as `wght` 700. GPUI cannot set an
    // axis, but the system family lists its weights as faces, and asking for 700 finds the one
    // with the advances the run was shaped with.
    let ink = |weight: &str| {
        // Unquoted: the generic family, which `paragraph` would quote into a family name.
        let built = build(&format!(
            "<p style=\"margin:0;font-size:20px;font-family:system-ui;{weight}\">Hamburgefonstiv</p>"
        ));
        let run = runs(&built).first().copied().expect("a run").clone();
        if weight.ends_with("700") {
            assert!(
                run.variations.iter().any(|v| v.tag == FontTag::WEIGHT),
                "bold San Francisco is an axis value: {:?}",
                run.variations
            );
        }
        let mut scene = Scene::new(built.list.items().to_vec(), built.resources, 240.0, 40.0);
        let shot = scene.shot();
        let kinds: Vec<_> = shot.report.iter().map(|d| d.kind).collect();
        (shot.count(0.0, 0.0, 240.0, 40.0, inked), kinds)
    };
    let (regular, _) = ink("font-weight:400");
    let (bold, kinds) = ink("font-weight:700");
    assert!(
        !kinds.contains(&DegradedKind::FontVariationsDropped),
        "{kinds:?}"
    );
    assert!(
        bold > regular + regular / 10,
        "bold inks more than regular: {bold} vs {regular}"
    );
}

#[test]
fn paint_text_lands_in_the_same_place_at_1x_and_2x() {
    let built = build(&paragraph("Helvetica", "color:black", "Scale"));
    let mut scene = Scene::new(built.list.items().to_vec(), built.resources, 120.0, 40.0);
    let ink_box = |shot: &super::harness::Shot| {
        let mut xs = Vec::new();
        for x in 0..120_u8 {
            if shot.count(f32::from(x), 0.0, 1.0, 40.0, inked) > 0 {
                xs.push(x);
            }
        }
        (xs.first().copied(), xs.last().copied())
    };
    scene.set_scale(1.0);
    let one = ink_box(&scene.shot());
    scene.set_scale(2.0);
    let two = ink_box(&scene.shot());
    let (Some(l1), Some(r1)) = one else {
        panic!("ink at 1x")
    };
    let (Some(l2), Some(r2)) = two else {
        panic!("ink at 2x")
    };
    assert!(
        l1.abs_diff(l2) <= 1 && r1.abs_diff(r2) <= 1,
        "1x {one:?} vs 2x {two:?}"
    );
}

#[test]
fn paint_text_clipped_to_its_background_falls_back_to_the_background_colour() {
    // GPUI cannot cut a background to glyphs. Without a rasteriser the painter neither paints
    // the gradient as a block nor drops the (transparent) text: it paints the glyphs in the
    // background's colour, and says so.
    let built = build(
        "<p style=\"margin:0;font:30px Helvetica;color:transparent;\
         background:linear-gradient(rgb(220,0,0),rgb(220,0,0));background-clip:text\">Clip</p>",
    );
    // The flat list: clips as push and pop pairs, as the view hands it over.
    let flat = built.list.resolved().items().to_vec();
    let mut scene = Scene::new(flat, built.resources, 200.0, 50.0);
    let shot = scene.shot();
    let red = |p: image::Rgba<u8>| p.0[0] > 150 && p.0[1] < 90 && p.0[2] < 90;
    let ink = shot.count(0.0, 0.0, 200.0, 50.0, red);
    let all = shot.count(0.0, 0.0, 200.0, 50.0, inked);
    assert!(ink > 50, "the glyphs are painted red: {ink}");
    assert!(all < 2000, "no block was painted: {all} inked pixels");
    let kinds: Vec<_> = shot.report.iter().map(|d| d.kind).collect();
    assert!(
        kinds.contains(&DegradedKind::Approximated(
            crate::domain::classifier::RasterReason::TextClip
        )),
        "{kinds:?}"
    );
}
