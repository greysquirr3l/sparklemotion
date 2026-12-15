//! Images, resource deduplication, and failures.

use std::sync::LazyLock;

use super::png::solid;
use crate::adapters::secondary::engine::{EmbeddedLoader, EngineDocument, EngineOptions};
use crate::domain::build_report::{DiagnosticKind, DisplayListBuild};
use crate::domain::image::ImageFit;
use crate::domain::item::DisplayItem;
use crate::domain::resources::{ImageData, Resource};

static RED_4X2: LazyLock<Vec<u8>> = LazyLock::new(|| solid(4, 2, [255, 0, 0, 255]));
static BLUE_2X2: LazyLock<Vec<u8>> = LazyLock::new(|| solid(2, 2, [0, 0, 255, 255]));
static GARBAGE: &[u8] = b"this is not an image";

fn page(body: &str, css: &str) -> DisplayListBuild {
    let options = EngineOptions::default()
        .with_base_url("embedded://app/index.html")
        .with_loader(EmbeddedLoader::new([
            ("/red.png", RED_4X2.as_slice()),
            ("/same.png", RED_4X2.as_slice()),
            ("/blue.png", BLUE_2X2.as_slice()),
            ("/bad.png", GARBAGE),
        ]));
    let mut doc =
        EngineDocument::from_html(&format!("<body>{body}</body>"), options).expect("parses");
    doc.add_stylesheet(&format!("html,body{{margin:0}}{css}"))
        .expect("adds");
    doc.resolve(0.0).expect("resolves");
    // CSS images are not critical resources: they arrive after the first resolve.
    doc.resolve(0.1).expect("resolves again");
    super::support::flat(doc.build_display_list().expect("builds"))
}

fn images(b: &DisplayListBuild) -> Vec<&crate::domain::image::ImageItem> {
    b.list
        .items()
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Image(i) => Some(i),
            _ => None,
        })
        .collect()
}

#[test]
fn an_img_becomes_an_image_item_over_its_content_box() {
    let b = page(
        "<img src=red.png style='width:40px;height:20px;object-fit:cover'>",
        "",
    );
    let i = images(&b);
    assert_eq!(i.len(), 1);
    assert_eq!(
        (i[0].rect.size.width.0, i[0].rect.size.height.0),
        (40.0, 20.0)
    );
    assert_eq!(i[0].fit, ImageFit::Cover);
    let Some(Resource::Image(ImageData::Rgba8 {
        width,
        height,
        pixels,
    })) = b.resources.get(i[0].resource)
    else {
        panic!("decoded pixels in the table");
    };
    assert_eq!((*width, *height, pixels.len()), (4, 2, 32));
    assert_eq!(&pixels[..4], &[255, 0, 0, 255]);
}

#[test]
fn equal_images_from_different_urls_share_one_resource() {
    let b = page(
        "<img src=red.png width=10 height=5><img src=same.png width=10 height=5>\
         <img src=red.png width=10 height=5><img src=blue.png width=10 height=5>",
        "",
    );
    let i = images(&b);
    assert_eq!(i.len(), 4);
    assert_eq!(i[0].resource, i[1].resource);
    assert_eq!(i[0].resource, i[2].resource);
    assert_ne!(i[0].resource, i[3].resource);
    assert_eq!(b.resources.len(), 2);
    assert!(b.list.validate_resources(&b.resources).is_ok());
}

#[test]
fn a_non_default_object_position_is_resolved_and_clipped() {
    let b = page(
        "<img src=blue.png style='width:40px;height:20px;object-fit:none;object-position:left top'>",
        "",
    );
    let list = b.list.items();
    assert!(matches!(list[0], DisplayItem::PushClip(_)));
    let DisplayItem::Image(i) = &list[1] else {
        panic!("image")
    };
    assert_eq!(
        (i.rect.origin.x.0, i.rect.origin.y.0, i.rect.size.width.0),
        (0.0, 0.0, 2.0)
    );
    assert_eq!(i.fit, ImageFit::Fill);
}

#[test]
fn a_background_image_is_placed_and_tiled() {
    let b = page(
        "<div></div>",
        "div{width:10px;height:4px;background:url(blue.png) 0 0 / 2px 2px repeat-x}",
    );
    let i = images(&b);
    assert_eq!(i.len(), 5);
    assert_eq!(i[1].rect.origin.x.0, 2.0);
}

#[test]
fn an_undecodable_image_leaves_a_box_without_items_and_one_diagnostic() {
    let b = page(
        "<img src=bad.png width=10 height=10><img src=bad.png width=10 height=10>",
        "",
    );
    assert_eq!(images(&b).len(), 0);
    let d: Vec<_> = b
        .diagnostics
        .iter()
        .filter(|d| d.kind == DiagnosticKind::UndecodableImage)
        .collect();
    assert_eq!((d.len(), d[0].count), (1, 2));
}

#[test]
fn rounded_corners_go_on_the_image_item() {
    let b = page(
        "<img src=red.png style='width:20px;height:20px;border-radius:5px'>",
        "",
    );
    assert_eq!(images(&b)[0].radii.top_left.x.0, 5.0);
}
