//! Helpers the matrix rows share.

use std::cell::Cell;

use crate::adapters::secondary::css_shim::ExtractedKind;
use crate::adapters::secondary::engine::{EngineDocument, EngineOptions};
use crate::domain::ids::NodeId;

use super::{Effect, Observation};

thread_local! {
    /// Whether the rows run against the engine alone, without the CSS shim.
    static RAW: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` with every document the probes make reading CSS raw (`true`) or through the shim.
pub fn in_mode<T>(raw: bool, f: impl FnOnce() -> T) -> T {
    let before = RAW.with(|r| r.replace(raw));
    let out = f();
    RAW.with(|r| r.set(before));
    out
}

/// True while the rows run against the engine alone.
pub fn raw() -> bool {
    RAW.with(Cell::get)
}

fn options() -> EngineOptions {
    if raw() {
        EngineOptions::default().with_raw_css()
    } else {
        EngineOptions::default()
    }
}

/// One probe: a feature, how `@supports` is asked about it, and the check.
pub struct Row {
    pub feature: &'static str,
    /// The `@supports` condition that names the feature, or empty when none applies.
    pub supports: &'static str,
    /// The task that owns the missing behaviour.
    pub owner: &'static str,
    /// What the check looks at, in a few words.
    pub evidence: &'static str,
    pub check: fn() -> Observation,
}

pub const fn row(
    feature: &'static str,
    supports: &'static str,
    owner: &'static str,
    evidence: &'static str,
    check: fn() -> Observation,
) -> Row {
    Row {
        feature,
        supports,
        owner,
        evidence,
        check,
    }
}

const RESET: &str = "html,body{margin:0;padding:0}";

/// A parsed, styled, resolved page at 800 by 600.
pub struct Page {
    pub doc: EngineDocument,
    pub sheet: NodeId,
}

pub fn page(html: &str, css: &str) -> Page {
    let mut doc = EngineDocument::from_html(html, options()).expect("parses");
    doc.add_stylesheet(RESET).expect("reset");
    let sheet = doc.add_stylesheet(css).expect("sheet");
    doc.resolve(0.0).expect("resolve");
    Page { doc, sheet }
}

/// A document used only to ask `@supports` and declaration questions.
pub fn bare() -> EngineDocument {
    EngineDocument::from_html("<p>", options()).expect("parses")
}

impl Page {
    pub fn id(&self, id: &str) -> NodeId {
        self.doc.element_by_id(id).expect("element exists")
    }

    pub fn resolve(&mut self, at: f64) {
        self.doc.resolve(at).expect("resolve");
    }

    /// `(x, y, width, height)` of the element.
    pub fn xywh(&self, id: &str) -> (f32, f32, f32, f32) {
        let r = self.doc.rect_of(self.id(id)).expect("box");
        (r.origin.x.0, r.origin.y.0, r.size.width.0, r.size.height.0)
    }

    pub fn w(&self, id: &str) -> f32 {
        self.xywh(id).2
    }

    pub fn h(&self, id: &str) -> f32 {
        self.xywh(id).3
    }

    pub fn computed(&self, id: &str, property: &str) -> String {
        self.doc
            .computed_style(self.id(id), property)
            .expect("computed")
    }

    /// The CSS text of the rule at `path` of the page's own stylesheet.
    pub fn rule(&self, path: &[usize]) -> Option<String> {
        self.doc.rule_css_text(self.sheet, path)
    }

    /// The shim took a rule of this kind out of the page's stylesheets for Sparklemotion to implement.
    pub fn extracted(&self, starting_style: bool) -> bool {
        self.doc.css_extracted_rules().iter().any(|r| {
            matches!(
                (&r.kind, starting_style),
                (ExtractedKind::StartingStyle, true)
                    | (ExtractedKind::Container { condition: _ }, false)
            )
        })
    }
}

pub fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.6
}

pub const fn seen(yes: bool) -> Effect {
    if yes { Effect::Yes } else { Effect::No }
}

pub const fn obs(parsed: bool, effect: Effect) -> Observation {
    Observation { parsed, effect }
}

/// Whether `#t { property: value }` changes the computed value of `read` on `<div id=t>`.
pub fn computed_changes(property: &str, value: &str, read: &str) -> Observation {
    let html = "<body><div id=t></div></body>";
    let base = page(html, "").computed("t", read);
    let with = page(html, &format!("#t{{{property}:{value}}}")).computed("t", read);
    let effect = if base.is_empty() && with.is_empty() {
        Effect::Cannot("the engine does not serialise this property's computed value")
    } else {
        seen(base != with)
    };
    obs(bare().declaration_is_valid(property, value), effect)
}
