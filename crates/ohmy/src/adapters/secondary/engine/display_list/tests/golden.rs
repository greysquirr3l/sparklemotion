//! Golden tests: HTML fixtures to serialised display lists, compared with checked-in files.
//!
//! Fixtures and goldens live in `crates/ohmy/tests/golden/`: `name.html` and `name.json`. To
//! rewrite the goldens after an intended change, run
//!
//! ```text
//! OHMY_BLESS=1 cargo test -p ohmy --features document,serde display_list::tests::golden
//! ```
//!
//! and review the diff. `OHMY_BLESS` rewrites only when it is exactly `1`.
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
pub(super) const FONT_FAMILY: &str = "Ohmy Golden";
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

fn check(name: &str) {
    let (_, build) = load(name);
    let got = serialise(&build);
    let path = dir().join(format!("{name}.json"));
    if std::env::var("OHMY_BLESS").is_ok_and(|v| v == "1") {
        std::fs::write(&path, &got).expect("writes the golden");
        return;
    }
    let want = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("{} is missing; run with OHMY_BLESS=1", path.display()));
    if got != want {
        let line = got
            .lines()
            .zip(want.lines())
            .position(|(a, b)| a != b)
            .unwrap_or_else(|| got.lines().count().min(want.lines().count()));
        panic!(
            "golden {name} differs at line {} (got `{}`, want `{}`); rerun with OHMY_BLESS=1 if intended",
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
