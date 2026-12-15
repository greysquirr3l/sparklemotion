//! Golden tests: HTML fixtures to serialised display lists, compared with checked-in files.
//!
//! Fixtures and goldens live in `crates/sparklemotion/tests/golden/`: `name.html` and `name.json`. To
//! rewrite the goldens after an intended change, run
//!
//! ```text
//! SPARKLEMOTION_BLESS=1 cargo test -p sparklemotion --features document,serde display_list::tests::golden
//! ```
//!
//! and review the diff. `SPARKLEMOTION_BLESS` rewrites only when it is exactly `1`.
//!
//! Every fixture sets its text in a font built in code (see `test_font`), so baselines, line
//! heights and glyph advances are the same on every machine and the golden pins them. A glyph run
//! is stored with its origin, size, colour, font resource, decorations, shadows, glyph count and
//! the glyph positions rounded to 1/64 px; glyph ids are left out. Node ids are renumbered in
//! order of first use.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::LazyLock;

use serde_json::{Map, Value, json};

use super::png::solid;
use crate::adapters::secondary::engine::{
    EmbeddedLoader, EngineDocument, EngineError, EngineOptions,
};
use crate::adapters::secondary::test_font;
use crate::domain::build_report::DisplayListBuild;
use crate::domain::classifier::classify_list;
use crate::domain::resources::Resource;

static RED: LazyLock<Vec<u8>> = LazyLock::new(|| solid(4, 2, [255, 0, 0, 255]));
static BLUE: LazyLock<Vec<u8>> = LazyLock::new(|| solid(2, 2, [0, 0, 255, 255]));
/// The family name of the font every fixture uses.
pub(super) const FONT_FAMILY: &str = "Sparklemotion Golden";
static FONT: LazyLock<Vec<u8>> = LazyLock::new(|| test_font::ttf(FONT_FAMILY, 400, false));

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

/// Parses and resolves a fixture page the way the goldens were made, and builds its list.
pub(super) fn load(name: &str) -> (EngineDocument, DisplayListBuild) {
    let html = std::fs::read_to_string(dir().join(format!("{name}.html"))).expect("fixture");
    let options = EngineOptions::default()
        .with_base_url("embedded://app/index.html")
        .with_loader(EmbeddedLoader::new([
            ("/red.png", RED.as_slice()),
            ("/blue.png", BLUE.as_slice()),
            ("/g.ttf", FONT.as_slice()),
        ]));
    let mut doc = EngineDocument::from_html(&html, options).expect("parses");
    doc.resolve(0.0).expect("resolves");
    doc.resolve(0.1)
        .expect("resolves again, so CSS images are in");
    let build = doc.build_display_list().expect("builds");
    (doc, build)
}

/// The names of the fixtures.
pub(super) const FIXTURES: [&str; 5] = [
    "every_kind",
    "colours",
    "collapsing_header",
    "input_field",
    "split_button",
];

fn renumber(value: &mut Value, ids: &mut HashMap<u64, usize>) {
    match value {
        Value::Object(map) => {
            for (key, v) in map.iter_mut() {
                if key == "node" {
                    if let Some(n) = v.as_u64() {
                        let next = ids.len();
                        *v = json!(*ids.entry(n).or_insert(next));
                    }
                } else {
                    renumber(v, ids);
                }
            }
            if let Some(Value::Object(run)) = map.get_mut("GlyphRun") {
                pin_run(run);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|v| renumber(v, ids)),
        _ => {}
    }
}

/// Replaces a run's glyph ids with their count and rounded positions, and rounds its origin.
fn pin_run(run: &mut Map<String, Value>) {
    let positions: Vec<Value> =
        run.get("glyphs")
            .and_then(Value::as_array)
            .map_or_default(|glyphs| {
                glyphs
                    .iter()
                    .map(|g| json!([round(&g["x"]), round(&g["y"])]))
                    .collect()
            });
    run.insert(
        "glyphs".to_owned(),
        json!({ "count": positions.len(), "positions": positions }),
    );
    if let Some(origin) = run.get_mut("origin") {
        *origin = json!({ "x": round(&origin["x"]), "y": round(&origin["y"]) });
    }
}

/// A number rounded to 1/64, so float noise between machines does not show.
fn round(v: &Value) -> Value {
    json!((v.as_f64().unwrap_or(0.0) * 64.0).round() / 64.0)
}

/// The golden text of a build.
pub(super) fn serialise(build: &DisplayListBuild) -> String {
    let mut items = serde_json::to_value(&build.list).expect("serialises");
    renumber(&mut items, &mut HashMap::new());
    let mut resources = Vec::new();
    for (id, resource) in build.resources.iter() {
        resources.push(match resource {
            Resource::Font(font) => {
                let mut value = serde_json::to_value(font).expect("serialises");
                if let Some(map) = value.as_object_mut() {
                    map.remove("bytes");
                }
                json!({ "id": id.0, "font": value })
            }
            Resource::Image(image) => {
                let value = serde_json::to_value(image).expect("serialises");
                json!({ "id": id.0, "image": value })
            }
        });
    }
    let diagnostics: Vec<Value> = build
        .diagnostics
        .iter()
        .map(|d| json!({ "kind": format!("{:?}", d.kind), "count": d.count }))
        .collect();
    let mut root = Map::new();
    root.insert("items".to_owned(), items);
    root.insert("resources".to_owned(), Value::Array(resources));
    root.insert("diagnostics".to_owned(), Value::Array(diagnostics));
    let mut text = serde_json::to_string_pretty(&Value::Object(root)).expect("prints");
    text.push('\n');
    text
}

/// Equal structure, with numbers allowed to differ by float noise: colour conversions give
/// results that differ in the seventh digit between platforms, far below a channel step.
fn close(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => (x - y).abs() <= 1e-5,
            _ => x == y,
        },
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| close(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| close(v, w)))
        }
        _ => a == b,
    }
}

fn check(name: &str) {
    let (_, build) = load(name);
    let got = serialise(&build);
    let path = dir().join(format!("{name}.json"));
    if std::env::var("SPARKLEMOTION_BLESS").is_ok_and(|v| v == "1") {
        std::fs::write(&path, &got).expect("writes the golden");
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "{} is missing; run with SPARKLEMOTION_BLESS=1",
            path.display()
        )
    });
    let same = match (
        serde_json::from_str::<Value>(&got),
        serde_json::from_str::<Value>(&want),
    ) {
        (Ok(a), Ok(b)) => close(&a, &b),
        _ => got == want,
    };
    if !same {
        let line = got
            .lines()
            .zip(want.lines())
            .position(|(a, b)| a != b)
            .unwrap_or_else(|| got.lines().count().min(want.lines().count()));
        panic!(
            "golden {name} differs at line {} (got `{}`, want `{}`); rerun with SPARKLEMOTION_BLESS=1 if intended",
            line + 1,
            got.lines().nth(line).unwrap_or("<end>"),
            want.lines().nth(line).unwrap_or("<end>"),
        );
    }
}

#[test]
fn every_kind_matches_its_golden() {
    check("every_kind");
}

#[test]
fn colours_match_their_golden() {
    check("colours");
}

#[test]
fn collapsing_header_matches_its_golden() {
    check("collapsing_header");
}

#[test]
fn input_field_matches_its_golden() {
    check("input_field");
}

#[test]
fn split_button_matches_its_golden() {
    check("split_button");
}

#[test]
fn the_classifier_accepts_every_golden_list() {
    for name in FIXTURES {
        let (_, build) = load(name);
        let decisions = classify_list(&build.list);
        assert_eq!(decisions.len(), build.list.items().len(), "{name}");
        assert!(
            build.list.validate_resources(&build.resources).is_ok(),
            "{name}"
        );
    }
}

#[test]
fn every_item_maps_back_to_a_real_node() {
    // A pseudo-element such as `::after` is a node of the tree but not an element, so the box
    // lookup answers `NotAnElement` for it; only a node the document lacks is a failure.
    for name in FIXTURES {
        let (doc, build) = load(name);
        assert!(!build.list.items().is_empty(), "{name}");
        for item in build.list.items() {
            let known = (doc.text_content(item.node()), doc.rect_of(item.node()));
            assert!(
                known.0.is_ok() && !matches!(known.1, Err(EngineError::NodeNotFound(_))),
                "{name}: {item:?} names a node the document does not have: {known:?}"
            );
        }
    }
}

#[test]
fn rebuilding_gives_the_same_list() {
    for name in FIXTURES {
        let (doc, first) = load(name);
        assert_eq!(doc.build_display_list().expect("builds"), first, "{name}");
    }
}

#[test]
fn every_golden_run_is_set_in_the_bundled_font() {
    use crate::domain::item::DisplayItem;
    let mut runs = 0;
    for name in FIXTURES {
        let (_, build) = load(name);
        for item in build.list.items() {
            if let DisplayItem::GlyphRun(run) = item {
                runs += 1;
                let font = build.resources.font(run.font).expect("font in table");
                assert_eq!(
                    font.family_name.as_deref(),
                    Some(FONT_FAMILY),
                    "{name}: a run fell back to a system font, so its positions would depend on the machine"
                );
            }
        }
    }
    assert!(runs >= 5, "the fixtures hold text");
}

#[test]
fn a_placeholder_is_set_in_the_page_font_the_document_loaded() {
    use crate::domain::item::DisplayItem;
    // The rule renames the font, as the fixtures' `G` does: the placeholder's layout shares
    // Blitz's collection, where the font is registered under the rule's name.
    let html = "<style>@font-face{font-family:Renamed;src:url(g.ttf)}\
         input{font-family:Renamed;font-size:16px}</style><input placeholder=Hello>";
    let options = EngineOptions::default()
        .with_base_url("embedded://app/index.html")
        .with_loader(EmbeddedLoader::new([("/g.ttf", FONT.as_slice())]));
    let mut doc = EngineDocument::from_html(html, options).expect("parses");
    doc.resolve(0.0).expect("resolves");
    doc.resolve(0.1).expect("resolves with the font in");
    let build = doc.build_display_list().expect("builds");
    let families: Vec<Option<String>> = build
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::GlyphRun(run) => build.resources.font(run.font),
            _ => None,
        })
        .map(|font| font.family_name.clone())
        .collect();
    assert_eq!(families, [Some(FONT_FAMILY.to_owned())]);
}

/// The times `animation_frames` is frozen at, in seconds after its animations start.
const FROZEN_AT: [f64; 4] = [0.25, 0.5, 0.75, 1.0];

/// `animation_frames` at each of [`FROZEN_AT`]: the engine runs the keyframe animations, and
/// the opacity transition started at time 0 is a binding, applied to the list as the presenter
/// applies it. The same clock values give the same frames.
fn frozen_frames() -> String {
    let (mut doc, _) = load("animation_frames");
    let fade = doc.element_by_id("f").expect("exists");
    doc.add_class(fade, "on").expect("starts the transition");
    // The keyframe animations started at the load's first resolve, at 0.
    doc.resolve(0.0).expect("resolves");
    let mut frames = Vec::new();
    for at in FROZEN_AT {
        doc.resolve(at).expect("resolves");
        let mut build = doc.build_display_list().expect("builds");
        for binding in &build.bindings {
            if let Some(value) = binding.value_at(at) {
                build.list.bind(binding.node, &value);
            }
        }
        let frame: Value = serde_json::from_str(&serialise(&build)).expect("json");
        frames.push(json!({ "at": at, "frame": frame }));
    }
    let mut text = serde_json::to_string_pretty(&json!({ "frames": frames })).expect("prints");
    text.push('\n');
    text
}

#[test]
fn animation_frozen_at_fixed_times_matches_its_golden() {
    let got = frozen_frames();
    assert_eq!(got, frozen_frames(), "the same times give the same frames");
    let path = dir().join("animation_frames.json");
    if std::env::var("SPARKLEMOTION_BLESS").is_ok_and(|v| v == "1") {
        std::fs::write(&path, &got).expect("writes the golden");
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "{} is missing; run with SPARKLEMOTION_BLESS=1",
            path.display()
        )
    });
    assert!(
        got == want,
        "animation_frames differs from its golden; rerun with SPARKLEMOTION_BLESS=1 if intended"
    );
}
