//! Transforms in CSS pixels at any device scale.

use crate::adapters::secondary::engine::{EngineDocument, EngineOptions};
use crate::domain::geometry::{Px, Scale};
use crate::domain::item::DisplayItem;
use crate::domain::stacking::Transform;
use crate::domain::viewport::{MediaFeatures, Viewport};

#[test]
fn a_translation_is_in_css_pixels_on_a_2x_display() {
    let mut doc = EngineDocument::from_html(
        "<div id=t style='width:10px;height:10px;translate:10px 4px'></div>",
        EngineOptions::default(),
    )
    .expect("parses");
    doc.set_media(MediaFeatures {
        viewport: Viewport::new(Px(800.0), Px(600.0), Scale::new(2.0).expect("a scale"))
            .expect("a viewport"),
        ..MediaFeatures::default()
    })
    .expect("media");
    doc.resolve(0.0).expect("resolve");
    let t = doc.element_by_id("t").expect("exists");
    let m = doc
        .transform_of(t)
        .expect("an element")
        .expect("a transform");
    assert_eq!(
        (m.e, m.f),
        (10.0, 4.0),
        "Blitz keeps device pixels; Sparklemotion reads CSS pixels"
    );
    let list = doc.build_display_list().expect("builds").list;
    let painted = list.items().iter().find_map(|item| match item {
        DisplayItem::PushStackingContext(push) if push.node == t => Some(push.transform),
        _ => None,
    });
    let Some(Transform::Affine(m)) = painted else {
        panic!("a transformed stacking context, got {painted:?}");
    };
    assert_eq!((m.e, m.f), (10.0, 4.0));
}
