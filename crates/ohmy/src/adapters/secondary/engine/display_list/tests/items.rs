//! What each kind of CSS turns into.

use super::support::{build, items};
use crate::domain::border::BorderStyle;
use crate::domain::build_report::{DiagnosticKind, DisplayListBuild};
use crate::domain::clip::ClipShape;
use crate::domain::color::ColorSpace;
use crate::domain::fill::Fill;
use crate::domain::item::DisplayItem;
use crate::domain::shadow::ShadowKind;
use crate::domain::text::{DecorationLine, DecorationStyle};

const RESET: &str = "html,body{margin:0}";

fn page(body: &str, css: &str) -> DisplayListBuild {
    build(&format!("<body>{body}</body>"), &format!("{RESET}{css}"))
}

fn fills(b: &DisplayListBuild) -> Vec<&crate::domain::fill::FillItem> {
    items(b)
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Fill(f) => Some(f),
            _ => None,
        })
        .collect()
}

#[test]
fn a_solid_background_is_one_fill_over_the_border_box() {
    let b = page(
        "<div></div>",
        "div{width:40px;height:20px;background:#336699}",
    );
    let f = fills(&b);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].shape.rect.size.width.0, 40.0);
    assert_eq!(
        f[0].fill,
        Fill::Solid(crate::domain::color::Rgba::srgb8(0x33, 0x66, 0x99, 255))
    );
}

#[test]
fn a_transparent_box_emits_nothing() {
    let b = page("<div></div>", "div{width:40px;height:20px}");
    assert_eq!(items(&b), []);
}

#[test]
fn background_clip_and_origin_pick_the_box() {
    let b = page(
        "<div></div>",
        "div{width:40px;height:20px;padding:5px;border:3px solid red;background:blue;background-clip:content-box}",
    );
    let f = fills(&b);
    assert_eq!(
        (f[0].shape.rect.origin.x.0, f[0].shape.rect.size.width.0),
        (8.0, 40.0)
    );
}

#[test]
fn gradients_keep_kind_stops_and_space() {
    let b = page(
        "<div id=l></div><div id=r></div><div id=c></div><div id=p></div>",
        "div{width:100px;height:50px}\
         #l{background:linear-gradient(to right in oklab, red 0%, lime 30%, blue 100%)}\
         #r{background:radial-gradient(circle 20px at 10px 10px, red, blue)}\
         #c{background:conic-gradient(from 90deg, red, lime, blue, red)}\
         #p{background:repeating-linear-gradient(45deg, red 0 10px, blue 10px 20px)}",
    );
    let f = fills(&b);
    let Fill::Linear(l) = &f[0].fill else {
        panic!("linear: {:?}", f[0].fill)
    };
    assert_eq!(
        (l.angle_degrees, l.stops.len(), l.space),
        (90.0, 3, ColorSpace::Oklab)
    );
    assert!((l.stops.as_slice()[1].offset - 0.3).abs() < 1e-4);
    let Fill::Radial(r) = &f[1].fill else {
        panic!("radial")
    };
    assert_eq!((r.radii.width.0, r.center.x.0), (20.0, 10.0));
    let Fill::Conic(c) = &f[2].fill else {
        panic!("conic")
    };
    assert_eq!((c.from_degrees, c.stops.len()), (90.0, 4));
    let Fill::Linear(p) = &f[3].fill else {
        panic!("repeating")
    };
    assert_eq!(p.repeat, crate::domain::fill::Repeat::Repeating);
    assert_eq!(p.stops.len(), 4);
}

#[test]
fn repeated_backgrounds_are_cut_to_the_clip_box() {
    let b = page(
        "<div></div>",
        "div{width:50px;height:20px;background:linear-gradient(red,blue) 0 0/20px 20px repeat-x}",
    );
    let kinds: Vec<_> = items(&b).iter().map(std::mem::discriminant).collect();
    assert!(
        matches!(items(&b)[0], DisplayItem::PushClip(_)),
        "{kinds:?}"
    );
    assert_eq!(fills(&b).len(), 3);
    assert!(matches!(items(&b).last(), Some(DisplayItem::PopClip(_))));
}

#[test]
fn borders_carry_per_side_width_style_colour_and_radius() {
    let b = page(
        "<div></div>",
        "div{width:40px;height:20px;border-style:solid dashed double dotted;\
         border-width:1px 2px 3px 4px;border-color:red green blue black;border-radius:6px 2px}",
    );
    let DisplayItem::Border(border) = &items(&b)[0] else {
        panic!("border")
    };
    assert_eq!(
        (
            border.top.width.0,
            border.right.width.0,
            border.bottom.width.0,
            border.left.width.0
        ),
        (1.0, 2.0, 3.0, 4.0)
    );
    assert_eq!(
        (
            border.top.style,
            border.right.style,
            border.bottom.style,
            border.left.style
        ),
        (
            BorderStyle::Solid,
            BorderStyle::Dashed,
            BorderStyle::Double,
            BorderStyle::Dotted
        )
    );
    assert!(!border.has_uniform_color());
    assert_eq!(border.shape.radii.top_left.x.0, 6.0);
    assert_eq!(border.shape.radii.top_right.x.0, 2.0);
}

#[test]
fn overlapping_radii_scale_down_together() {
    let b = page(
        "<div></div>",
        "div{width:20px;height:20px;background:red;border-radius:20px}",
    );
    let f = fills(&b);
    assert_eq!(f[0].shape.radii.top_left.x.0, 10.0);
}

#[test]
fn box_shadows_split_into_outset_and_inset_items_in_order() {
    let b = page(
        "<div></div>",
        "div{width:40px;height:20px;background:#fff;\
         box-shadow:2px 3px 4px 1px rgba(0,0,0,.5), inset 0 0 5px red, 5px 5px blue}",
    );
    let kinds: Vec<&str> = items(&b)
        .iter()
        .map(|i| match i {
            DisplayItem::BoxShadow(s) if s.layers[0].kind == ShadowKind::Outset => "outset",
            DisplayItem::BoxShadow(_) => "inset",
            DisplayItem::Fill(_) => "fill",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["outset", "fill", "inset"]);
    let DisplayItem::BoxShadow(outset) = &items(&b)[0] else {
        panic!()
    };
    assert_eq!(outset.layers.len(), 2);
    assert_eq!(
        (
            outset.layers[0].offset_x.0,
            outset.layers[0].offset_y.0,
            outset.layers[0].blur.0,
            outset.layers[0].spread.0
        ),
        (2.0, 3.0, 4.0, 1.0)
    );
}

#[test]
fn overflow_hidden_clips_the_children_to_the_padding_box() {
    let b = page(
        "<div id=o><div id=k></div></div>",
        "#o{width:40px;height:20px;border:2px solid red;overflow:hidden;border-radius:5px}\
         #k{width:100px;height:100px;background:blue}",
    );
    let list = items(&b);
    let DisplayItem::PushClip(clip) = &list[1] else {
        panic!("{:?}", list[1])
    };
    let ClipShape::Rounded(rounded) = &clip.shape else {
        panic!("rounded")
    };
    assert_eq!(rounded.rect.size.width.0, 40.0);
    assert!(matches!(list[2], DisplayItem::Fill(_)));
    assert!(matches!(list[3], DisplayItem::PopClip(_)));
}

#[test]
fn a_scroll_container_is_a_scroll_frame_with_its_offset_and_content_size() {
    let b = super::support::built(
        "<body><div id=s><div id=k></div></div></body>",
        &format!(
            "{RESET}#s{{width:50px;height:50px;overflow:auto}}#k{{width:50px;height:200px;background:red}}"
        ),
    );
    let frame = b.placed.scroll_frame(b.node("s")).expect("a scroll frame");
    let node = b.placed.spatial()[frame.0 as usize];
    let crate::domain::spatial::SpatialKind::Scroll {
        scrollport,
        content_size,
        offset,
    } = node.kind
    else {
        panic!("{node:?}")
    };
    assert_eq!((offset.x.0, offset.y.0), (0.0, 0.0));
    assert_eq!(scrollport.size.height.0, 50.0);
    assert!(content_size.height.0 >= 200.0);
    let fill = b
        .placed
        .items()
        .iter()
        .position(|i| i.node() == b.node("k"))
        .expect("the child paints");
    assert_eq!(b.placed.places()[fill].spatial, frame);
}

#[test]
fn text_becomes_a_glyph_run_with_colour_size_and_a_font_resource() {
    let b = page("<p>Hi</p>", "p{margin:0;font-size:20px;color:#123456}");
    let run = items(&b)
        .iter()
        .find_map(|i| match i {
            DisplayItem::GlyphRun(r) => Some(r),
            _ => None,
        })
        .expect("a glyph run");
    assert_eq!(run.size.0, 20.0);
    assert_eq!(run.glyphs.len(), 2);
    assert_eq!(
        run.color,
        crate::domain::color::Rgba::srgb8(0x12, 0x34, 0x56, 255)
    );
    assert!(b.resources.font(run.font).is_some());
    assert!(run.glyphs[1].x.0 > 0.0);
}

#[test]
fn text_shadows_and_decorations_ride_on_the_run() {
    let b = page(
        "<p>Hi</p>",
        "p{margin:0;font-size:20px;text-shadow:1px 2px 3px red, 0 0 4px blue;\
         text-decoration:underline wavy green 3px}",
    );
    let run = items(&b)
        .iter()
        .find_map(|i| match i {
            DisplayItem::GlyphRun(r) => Some(r),
            _ => None,
        })
        .expect("a glyph run");
    assert_eq!(run.shadows.len(), 2);
    assert_eq!(
        (
            run.shadows[0].offset_x.0,
            run.shadows[0].offset_y.0,
            run.shadows[0].blur.0
        ),
        (1.0, 2.0, 3.0)
    );
    assert_eq!(run.decorations.len(), 1);
    let d = &run.decorations[0];
    assert_eq!(
        (d.line, d.style),
        (DecorationLine::Underline, DecorationStyle::Wavy)
    );
    assert_eq!(d.thickness.0, 3.0);
    assert!(d.length.0 > 10.0);
}

#[test]
fn inline_backgrounds_paint_behind_their_text() {
    let b = page(
        "<p>a<span style='background:red'>bc</span></p>",
        "p{margin:0}",
    );
    let tags: Vec<&str> = items(&b)
        .iter()
        .map(|i| match i {
            DisplayItem::Fill(_) => "fill",
            DisplayItem::GlyphRun(_) => "text",
            _ => "other",
        })
        .collect();
    assert_eq!(tags, ["text", "fill", "text"]);
}

#[test]
fn border_image_is_skipped_once_and_the_border_still_paints() {
    let b = page(
        "<div></div><div></div>",
        "div{width:20px;height:20px;border:4px solid red;\
         border-image:linear-gradient(red,blue) 1}",
    );
    let borders = items(&b)
        .iter()
        .filter(|i| matches!(i, DisplayItem::Border(_)))
        .count();
    assert_eq!(borders, 2);
    let d: Vec<_> = b
        .diagnostics
        .iter()
        .filter(|d| d.kind == DiagnosticKind::BorderImageSkipped)
        .collect();
    assert_eq!((d.len(), d[0].count), (1, 2));
}

#[test]
fn clip_path_becomes_a_path_clip_around_the_element() {
    let b = page(
        "<div></div>",
        "div{width:40px;height:40px;background:red;clip-path:circle(50%)}",
    );
    let list = items(&b);
    // The clip cuts the whole group, after its effects, so it opens outside the context.
    let DisplayItem::PushClip(c) = &list[0] else {
        panic!()
    };
    assert!(matches!(c.shape, ClipShape::Path(_)));
    assert!(matches!(list[1], DisplayItem::PushStackingContext(_)));
    assert!(matches!(list.last(), Some(DisplayItem::PopClip(_))));
}

#[test]
fn context_effects_are_carried_on_the_push() {
    let b = page(
        "<div></div>",
        "div{width:40px;height:40px;background:red;opacity:.25;filter:blur(2px) grayscale(.5);\
         backdrop-filter:blur(4px);mix-blend-mode:screen;isolation:isolate;transform:translate(10px,5px)}",
    );
    let DisplayItem::PushStackingContext(p) = &items(&b)[0] else {
        panic!()
    };
    assert_eq!(p.opacity.get(), 0.25);
    assert_eq!(p.filters.len(), 2);
    assert_eq!(p.backdrop_filters.len(), 1);
    assert_eq!(p.blend_mode, crate::domain::stacking::BlendMode::Screen);
    assert_eq!(p.isolation, crate::domain::stacking::Isolation::Isolate);
    let crate::domain::stacking::Transform::Affine(t) = p.transform else {
        panic!("affine")
    };
    assert_eq!((t.e, t.f), (10.0, 5.0));
}

#[test]
fn a_rotation_transform_is_expressed_about_the_transform_origin_in_document_space() {
    let b = page(
        "<div></div>",
        "div{margin:30px;width:40px;height:20px;background:red;transform:rotate(90deg)}",
    );
    let DisplayItem::PushStackingContext(p) = &items(&b)[0] else {
        panic!()
    };
    let crate::domain::stacking::Transform::Affine(t) = p.transform else {
        panic!("affine")
    };
    // The centre of the box (50, 40) stays put.
    let centre = t.apply(crate::domain::geometry::Point::new(
        crate::domain::geometry::Px(50.0),
        crate::domain::geometry::Px(40.0),
    ));
    assert!(
        (centre.x.0 - 50.0).abs() < 1e-3 && (centre.y.0 - 40.0).abs() < 1e-3,
        "{centre:?}"
    );
}

#[test]
fn a_changed_tree_is_refused_until_it_is_resolved() {
    let mut doc = crate::adapters::secondary::engine::EngineDocument::from_html(
        "<body><div id=a></div></body>",
        crate::adapters::secondary::engine::EngineOptions::default(),
    )
    .expect("parses");
    doc.resolve(0.0).expect("resolves");
    let a = doc.element_by_id("a").expect("a");
    doc.set_text(a, "x").expect("edits");
    assert!(matches!(
        doc.build_display_list(),
        Err(crate::adapters::secondary::engine::EngineError::NeedsResolve { operation: _ })
    ));
    doc.resolve(0.1).expect("resolves");
    assert!(doc.build_display_list().is_ok());
}

fn solid_of(b: &DisplayListBuild, index: usize) -> [u8; 4] {
    let Fill::Solid(c) = fills(b)[index].fill else {
        panic!("solid fill")
    };
    c.to_srgb8()
}

#[test]
fn computed_colours_reach_the_list_as_gamut_mapped_srgb() {
    let b = page(
        "<div></div><div></div><div></div><div></div><div></div><div></div>",
        "div{width:5px;height:5px}\
         div:nth-child(1){background:oklch(0.628 0.2577 29.23)}\
         div:nth-child(2){background:oklab(0.452014 -0.032457 -0.311528)}\
         div:nth-child(3){background:color-mix(in srgb, red 50%, blue)}\
         div:nth-child(4){background:color(display-p3 1 1 1)}\
         div:nth-child(5){background:rgb(10 20 30 / 0.5)}\
         div:nth-child(6){background:oklch(0.7 0.4 150)}",
    );
    let close = |got: [u8; 4], want: [u8; 4]| got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 1);
    assert!(
        close(solid_of(&b, 0), [255, 0, 0, 255]),
        "{:?}",
        solid_of(&b, 0)
    );
    assert!(
        close(solid_of(&b, 1), [0, 0, 255, 255]),
        "{:?}",
        solid_of(&b, 1)
    );
    assert!(
        close(solid_of(&b, 2), [128, 0, 128, 255]),
        "{:?}",
        solid_of(&b, 2)
    );
    assert_eq!(solid_of(&b, 3), [255, 255, 255, 255]);
    assert!(
        close(solid_of(&b, 4), [10, 20, 30, 128]),
        "{:?}",
        solid_of(&b, 4)
    );
    // An out-of-gamut colour is mapped into the cube, with its alpha kept.
    let Fill::Solid(wide) = fills(&b)[5].fill else {
        panic!()
    };
    assert!(wide.channels().iter().all(|c| (0.0..=1.0).contains(c)));
}

#[test]
fn current_colour_resolves_against_the_element_colour() {
    let b = page(
        "<div></div>",
        "div{width:20px;height:20px;color:#8040c0;border:2px solid currentColor}",
    );
    let DisplayItem::Border(border) = &items(&b)[0] else {
        panic!("border")
    };
    assert_eq!(border.top.color.to_srgb8(), [0x80, 0x40, 0xc0, 255]);
}

/// The colours of the glyph runs of a page, in order.
fn run_colours(b: &DisplayListBuild) -> Vec<[u8; 3]> {
    items(b)
        .iter()
        .filter_map(|i| match i {
            DisplayItem::GlyphRun(run) => {
                let c = run.color.gamut_mapped_srgb();
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "test colours are in 0..=1"
                )]
                let byte = |v: f32| (v * 255.0).round() as u8;
                Some([byte(c.r), byte(c.g), byte(c.b)])
            }
            _ => None,
        })
        .collect()
}

#[test]
fn an_empty_field_shows_its_placeholder_in_the_placeholder_colour() {
    let b = page(
        "<input placeholder=Email><input placeholder=Ignored value=Typed>\
         <input class=red placeholder=Styled><textarea placeholder=Message></textarea>",
        "input,textarea{color:#000}.red::placeholder{color:rgb(200,0,0);font-style:italic}",
    );
    assert_eq!(
        run_colours(&b),
        [[117, 117, 117], [0, 0, 0], [200, 0, 0], [117, 117, 117]],
        "Chrome's grey, the typed value in the field's colour, the author's colour, a textarea"
    );
}
