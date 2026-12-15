//! Round-trip tests for the display list wire format. They only compile with `--features serde`.
#![cfg(feature = "serde")]

use std::sync::Arc;

use sparklemotion::domain::border::{BorderItem, BorderSide, BorderStyle};
use sparklemotion::domain::clip::{ClipShape, PopClipItem, PushClipItem};
use sparklemotion::domain::color::{ColorSpace, Rgba};
use sparklemotion::domain::display_list::DisplayList;
use sparklemotion::domain::fill::{ColorStop, ColorStops, Fill, FillItem, LinearGradient, Repeat};
use sparklemotion::domain::geometry::{
    Affine2, CornerRadii, Point, Px, Radius, Rect, RoundedRect, Scale,
};
use sparklemotion::domain::ids::{GlyphId, NodeId, ResourceId};
use sparklemotion::domain::item::DisplayItem;
use sparklemotion::domain::resources::{FontData, ImageData, Resource, ResourceTable};
use sparklemotion::domain::shadow::{BoxShadowItem, ShadowKind, ShadowLayer};
use sparklemotion::domain::stacking::{
    BlendMode, Filter, Opacity, PopStackingContextItem, PushStackingContextItem, Transform,
};
use sparklemotion::domain::text::{GlyphRunItem, PositionedGlyph};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const fn rect() -> Rect {
    Rect::from_xywh(1.0, 2.0, 30.0, 40.0)
}

fn sample_list() -> Result<DisplayList, Box<dyn std::error::Error>> {
    let stops = ColorStops::new(vec![
        ColorStop {
            offset: 0.0,
            color: Rgba::display_p3(1.0, 0.0, 0.0, 1.0),
        },
        ColorStop {
            offset: 0.5,
            color: Rgba::srgb(0.0, 1.0, 0.0, 0.5),
        },
        ColorStop {
            offset: 1.0,
            color: Rgba::linear(0.0, 0.0, 1.0, 1.0),
        },
    ])?;
    let side = BorderSide {
        width: Px(2.0),
        style: BorderStyle::Dashed,
        color: Rgba::BLACK,
    };
    let mut ctx = PushStackingContextItem::plain(NodeId(1), rect());
    ctx.opacity = Opacity::new(0.5);
    ctx.transform = Transform::Affine(Affine2::rotate_degrees(15.0));
    ctx.filters = vec![Filter::Blur(Px(3.0))];
    ctx.blend_mode = BlendMode::Multiply;
    let shape = RoundedRect::new(
        rect(),
        CornerRadii::uniform(Radius {
            x: Px(4.0),
            y: Px(2.0),
        }),
    );
    Ok(DisplayList::new(vec![
        DisplayItem::PushStackingContext(ctx),
        DisplayItem::PushClip(PushClipItem {
            node: NodeId(2),
            shape: ClipShape::Rounded(shape),
        }),
        DisplayItem::Fill(FillItem {
            node: NodeId(3),
            shape,
            fill: Fill::Linear(LinearGradient {
                angle_degrees: 45.0,
                stops,
                space: ColorSpace::Oklab,
                repeat: Repeat::Repeating,
            }),
        }),
        DisplayItem::Border(BorderItem {
            node: NodeId(3),
            shape,
            top: side,
            right: side,
            bottom: side,
            left: BorderSide::NONE,
        }),
        DisplayItem::BoxShadow(BoxShadowItem {
            node: NodeId(3),
            shape,
            layers: vec![ShadowLayer {
                kind: ShadowKind::Inset,
                offset_x: Px(1.0),
                offset_y: Px(1.0),
                blur: Px(4.0),
                spread: Px(0.0),
                color: Rgba::BLACK,
            }],
        }),
        DisplayItem::GlyphRun(GlyphRunItem {
            node: NodeId(4),
            font: ResourceId(0),
            synthesis: sparklemotion::domain::font::FontSynthesis::NONE,
            variations: std::sync::Arc::from([]),
            size: Px(16.0),
            origin: Point::default(),
            glyphs: vec![PositionedGlyph {
                id: GlyphId(36),
                x: Px(0.0),
                y: Px(0.0),
            }],
            color: Rgba::BLACK,
            decorations: Vec::new(),
            shadows: std::sync::Arc::from([]),
        }),
        DisplayItem::PopClip(PopClipItem { node: NodeId(2) }),
        DisplayItem::PopStackingContext(PopStackingContextItem { node: NodeId(1) }),
    ])?)
}

#[test]
fn display_list_round_trips_through_json() -> TestResult {
    let list = sample_list()?;
    let json = serde_json::to_string(&list)?;
    let back: DisplayList = serde_json::from_str(&json)?;
    assert_eq!(back, list);
    Ok(())
}

#[test]
fn unbalanced_list_is_rejected_on_deserialize() -> TestResult {
    let list = sample_list()?;
    let mut value = serde_json::to_value(&list)?;
    value["items"]
        .as_array_mut()
        .ok_or("items are an array")?
        .pop();
    value["places"]
        .as_array_mut()
        .ok_or("places are an array")?
        .pop();
    assert!(serde_json::from_value::<DisplayList>(value).is_err());
    Ok(())
}

fn placed_list() -> Result<DisplayList, Box<dyn std::error::Error>> {
    use sparklemotion::domain::display_list::Parts;
    use sparklemotion::domain::geometry::{Point, Px, Size};
    use sparklemotion::domain::spatial::{
        ClipId, ClipNode, Place, SpatialId, SpatialKind, SpatialNode,
    };
    let fill = sample_list()?
        .items()
        .iter()
        .find(|i| matches!(i, DisplayItem::Fill(_)))
        .cloned()
        .ok_or("a fill")?;
    Ok(DisplayList::placed(Parts {
        items: vec![fill],
        places: vec![Place {
            spatial: SpatialId(1),
            clip: Some(ClipId(0)),
        }],
        spatial: vec![
            SpatialNode::root(NodeId(1), Rect::from_xywh(0.0, 0.0, 80.0, 60.0)),
            SpatialNode {
                parent: Some(SpatialId::ROOT),
                node: NodeId(2),
                kind: SpatialKind::Scroll {
                    scrollport: Rect::from_xywh(0.0, 0.0, 80.0, 60.0),
                    content_size: Size::new(Px(80.0), Px(400.0)),
                    offset: Point::new(Px(0.0), Px(12.0)),
                },
            },
        ],
        clips: vec![ClipNode {
            parent: None,
            spatial: SpatialId::ROOT,
            node: NodeId(2),
            shape: ClipShape::Rect(Rect::from_xywh(0.0, 0.0, 80.0, 60.0)),
        }],
    })?)
}

#[test]
fn a_placed_list_round_trips_with_its_tables() -> TestResult {
    let list = placed_list()?;
    let back: DisplayList = serde_json::from_str(&serde_json::to_string(&list)?)?;
    assert_eq!(back, list);
    Ok(())
}

#[test]
fn a_spatial_parent_after_its_child_is_rejected_on_deserialize() -> TestResult {
    let mut value = serde_json::to_value(placed_list()?)?;
    value["spatial"][1]["parent"] = serde_json::json!(1);
    assert!(serde_json::from_value::<DisplayList>(value).is_err());
    Ok(())
}

#[test]
fn resource_table_round_trips() -> TestResult {
    let mut table = ResourceTable::new();
    table.insert(Resource::Font(FontData::new(
        Arc::from(vec![1_u8, 2, 3]),
        0,
    )?));
    table.insert(Resource::Image(ImageData::rgba8(
        1,
        2,
        Arc::from(vec![0_u8; 8]),
    )?));
    let json = serde_json::to_string(&table)?;
    let back: ResourceTable = serde_json::from_str(&json)?;
    assert_eq!(back, table);
    Ok(())
}

#[test]
fn invalid_values_are_rejected_on_deserialize() {
    assert!(serde_json::from_str::<Scale>("0.0").is_err());
    assert!(serde_json::from_str::<ColorStops>("[]").is_err());
    let bad_pixels = r#"{"Rgba8":{"width":2,"height":2,"pixels":[0,0,0]}}"#;
    assert!(serde_json::from_str::<ImageData>(bad_pixels).is_err());
    let opacity: Result<Opacity, _> = serde_json::from_str("7.5");
    assert_eq!(opacity.map(Opacity::get).ok(), Some(1.0));
}

#[test]
fn empty_font_is_rejected_on_deserialize() -> TestResult {
    let font = FontData::new(Arc::from(vec![1_u8, 2]), 3)?;
    let json = serde_json::to_string(&font)?;
    assert_eq!(serde_json::from_str::<FontData>(&json)?, font);
    let empty = r#"{"face_index":0,"bytes":[]}"#;
    assert!(serde_json::from_str::<FontData>(empty).is_err());
    Ok(())
}

#[test]
fn inconsistent_resource_counter_is_rejected_on_deserialize() -> TestResult {
    let mut table = ResourceTable::new();
    table.insert(Resource::Font(FontData::new(Arc::from(vec![1_u8]), 0)?));
    table.insert(Resource::Font(FontData::new(Arc::from(vec![2_u8]), 0)?));
    let mut value = serde_json::to_value(&table)?;
    assert_eq!(
        serde_json::from_value::<ResourceTable>(value.clone())?,
        table
    );
    // A counter at or below the highest id would let the next insert overwrite a resource.
    for next in [0_u64, 1] {
        value["next"] = next.into();
        assert!(serde_json::from_value::<ResourceTable>(value.clone()).is_err());
    }
    Ok(())
}

#[test]
fn font_metadata_and_run_synthesis_round_trip() -> TestResult {
    use sparklemotion::domain::font::{
        FontMetadata, FontStyle, FontSynthesis, FontTag, FontVariation,
    };
    let font = FontData::with_metadata(
        Arc::from(vec![1_u8, 2, 3]),
        1,
        FontMetadata {
            family_name: Some("Test Sans".to_owned()),
            weight: 650,
            style: FontStyle::Oblique { degrees: 12.5 },
            is_color: true,
            variations: vec![FontVariation {
                tag: FontTag::WEIGHT,
                value: 400.0,
            }],
        },
    )?;
    let json = serde_json::to_string(&font)?;
    assert_eq!(serde_json::from_str::<FontData>(&json)?, font);
    assert_eq!(font.family_name.as_deref(), Some("Test Sans"));
    let run = GlyphRunItem {
        node: NodeId(1),
        font: ResourceId(0),
        synthesis: FontSynthesis {
            embolden: true,
            skew_degrees: Some(14.0),
        },
        variations: Arc::from([FontVariation {
            tag: FontTag::OPTICAL_SIZE,
            value: 18.0,
        }]),
        size: Px(12.0),
        origin: Point::default(),
        glyphs: Vec::new(),
        color: Rgba::BLACK,
        decorations: Vec::new(),
        shadows: Arc::from([]),
    };
    let json = serde_json::to_string(&run)?;
    assert_eq!(serde_json::from_str::<GlyphRunItem>(&json)?, run);
    Ok(())
}
