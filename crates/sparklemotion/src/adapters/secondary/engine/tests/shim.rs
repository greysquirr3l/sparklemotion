//! The CSS shim through the real engine: rewritten selectors match once the mirror attributes
//! are set, moved properties cascade, `@supports` and `@media` answers are truthful, extracted
//! rules are reported, and the limits hold.

use super::support::rect;
use crate::adapters::secondary::css_shim::{
    Capabilities, Capability, DiagnosticKind, ExtractedKind,
};
use crate::adapters::secondary::engine::{
    EmbeddedLoader, EngineDocument, EngineError, EngineOptions, LimitKind, Limits,
};
use crate::domain::element_state::ElementState;
use crate::domain::viewport::{ColorScheme, HoverCapability, MediaFeatures, MotionPreference};

const RESET: &str = "html,body{margin:0;padding:0}";

fn page(html: &str, css: &str) -> EngineDocument {
    page_with(html, css, EngineOptions::default())
}

fn page_with(html: &str, css: &str, options: EngineOptions) -> EngineDocument {
    let mut doc = EngineDocument::from_html(html, options).expect("parses");
    doc.add_stylesheet(RESET).expect("reset");
    doc.add_stylesheet(css).expect("sheet");
    doc.resolve(0.0).expect("resolve");
    doc
}

fn height(doc: &EngineDocument, id: &str) -> f32 {
    rect(doc, id).size.height.0
}

fn id(doc: &EngineDocument, id: &str) -> crate::domain::ids::NodeId {
    doc.element_by_id(id).expect("element")
}

#[test]
fn shim_focus_within_restyles_every_ancestor_and_clears_on_blur() {
    let html = "<body><div class=field id=f><label id=l>x</label>\
                <div id=w><input id=i></div></div><input id=other></body>";
    let css = "label{display:block;height:10px}.field:focus-within label{height:50px}";
    let mut doc = page(html, css);
    let input = id(&doc, "i");
    doc.set_state(input, ElementState::Focus, true)
        .expect("focus");
    doc.resolve(0.1).expect("resolve");
    assert_eq!(height(&doc, "l"), 50.0);
    for ancestor in ["w", "f"] {
        let node = id(&doc, ancestor);
        assert_eq!(
            doc.attribute(node, "data-sparklemotion-focus-within")
                .expect("reads"),
            Some(String::new()),
            "{ancestor}"
        );
    }
    let body = doc.query_selector("body").expect("q").expect("body");
    assert!(
        doc.attribute(body, "data-sparklemotion-focus-within")
            .expect("reads")
            .is_some()
    );

    // Focus moves out of the field: the old ancestors are cleared, the new element is marked.
    doc.set_state(input, ElementState::Focus, false)
        .expect("blur");
    let other = id(&doc, "other");
    doc.set_state(other, ElementState::Focus, true)
        .expect("focus");
    doc.resolve(0.2).expect("resolve");
    assert_eq!(height(&doc, "l"), 10.0);
    assert_eq!(
        doc.attribute(id(&doc, "f"), "data-sparklemotion-focus-within")
            .expect("reads"),
        None
    );
    assert!(
        doc.attribute(other, "data-sparklemotion-focus-within")
            .expect("reads")
            .is_some()
    );
    assert!(
        doc.attribute(body, "data-sparklemotion-focus-within")
            .expect("reads")
            .is_some()
    );
}

#[test]
fn shim_focus_visible_matches_through_its_mirror_and_clears() {
    let css = "button{display:block;box-sizing:border-box;height:10px}\
               button:focus-visible{height:50px}";
    let mut doc = page("<body><button id=b>x</button></body>", css);
    let b = id(&doc, "b");
    doc.set_state(b, ElementState::FocusVisible, true)
        .expect("ring");
    doc.resolve(0.1).expect("resolve");
    assert_eq!(height(&doc, "b"), 50.0);
    doc.set_state(b, ElementState::FocusVisible, false)
        .expect("no ring");
    doc.resolve(0.2).expect("resolve");
    assert_eq!(height(&doc, "b"), 10.0);
}

#[test]
fn shim_rewritten_guide_selectors_match_once_their_mirror_attributes_are_set() {
    let html = "<body><div class=field id=f><input id=i placeholder=x><label id=l>x</label></div>\
                <div class=split><button id=s>x</button><span class=chev id=c></span></div>\
                <div id=m></div></body>";
    let css = "label,.chev{display:block;height:10px}\
               .field:has(input:not(:placeholder-shown)) label{height:50px}\
               .split:has(+ :popover-open) .chev{height:50px}\
               .split:has(:popover-open) .chev{height:40px}";
    let mut doc = page(html, css);
    // The engine mirrors `:placeholder-shown` itself: the empty input shows its placeholder.
    assert_eq!(height(&doc, "l"), 10.0);
    let input = id(&doc, "i");
    doc.set_attribute(input, "value", "typed").expect("value");
    let button = id(&doc, "s");
    doc.set_attribute(button, "data-sparklemotion-popover-open", "")
        .expect("mirror");
    doc.resolve(0.1).expect("resolve");
    assert_eq!(height(&doc, "l"), 50.0, "a value hides the placeholder");
    assert_eq!(height(&doc, "c"), 40.0);
}

#[test]
fn shim_moved_properties_cascade_and_inherit_like_the_real_ones() {
    let html = "<body><div id=a><div id=b><div id=t></div></div></div></body>";
    let css = "#a{accent-color:#415f91;field-sizing:content}\
               #t{position:absolute;top:anchor(bottom);height:5px}";
    let doc = page(html, css);
    let b = id(&doc, "b");
    assert_eq!(
        doc.computed_style(b, "--sparklemotion-accent-color")
            .expect("computed")
            .trim(),
        "rgb(65, 95, 145)",
        "accent-color inherits, computed as a colour"
    );
    assert_eq!(
        doc.computed_style(b, "--sparklemotion-field-sizing")
            .expect("computed")
            .trim(),
        "",
        "field-sizing does not inherit"
    );
    let t = id(&doc, "t");
    assert_eq!(
        doc.computed_style(t, "--sparklemotion-top")
            .expect("computed")
            .trim(),
        "anchor(bottom)"
    );
    assert_eq!(rect(&doc, "t").origin.y.0, 0.0, "no `top` is applied");
}

#[test]
fn shim_set_style_property_moves_a_dropped_property() {
    let mut doc = page("<body><div id=a></div></body>", "");
    let a = id(&doc, "a");
    doc.set_style_property(a, "accent-color", "red")
        .expect("sets");
    doc.resolve(0.1).expect("resolve");
    assert_eq!(
        doc.computed_style(a, "--sparklemotion-accent-color")
            .expect("computed")
            .trim(),
        "rgb(255, 0, 0)"
    );
    doc.set_attribute(a, "style", "field-sizing: content; height: 7px")
        .expect("sets");
    assert_eq!(
        doc.attribute(a, "style").expect("reads").as_deref(),
        Some("--sparklemotion-field-sizing: content; height: 7px")
    );
}

#[test]
fn shim_supports_answers_and_the_guides_fallbacks_run() {
    let html = "<body><div id=h></div><div id=v></div><div id=a></div><div id=s></div></body>";
    let css = "div{height:1px}\
               @supports (animation-timeline: scroll()){#h{height:50px}}\
               @supports not (animation-timeline: scroll()){#h{height:20px}}\
               @supports selector(:focus-visible){#v{height:30px}}\
               @supports (accent-color: red){#a{height:40px}}\
               @supports not ((position: sticky) or (counter-increment: c)){#s{height:15px}}";
    let doc = page(html, css);
    assert_eq!(
        height(&doc, "h"),
        50.0,
        "scroll-driven animations are implemented"
    );
    assert_eq!(
        height(&doc, "v"),
        30.0,
        ":focus-visible works through the mirror"
    );
    assert_eq!(
        height(&doc, "a"),
        40.0,
        "accent-color is implemented through `--sparklemotion-accent-color`"
    );
    assert_eq!(height(&doc, "s"), 15.0);
    assert!(doc.supports("(animation-timeline: scroll())"));
    assert!(
        !doc.supports("(position: sticky)"),
        "the bare engine has no sticky"
    );
    assert!(doc.supports("selector(:focus-within)"));
    assert!(doc.supports("(display: grid)"));

    let earlier = Capabilities::default().with(Capability::ScrollDrivenAnimations, false);
    let doc = page_with(
        html,
        css,
        EngineOptions::default().with_capabilities(earlier),
    );
    assert_eq!(
        height(&doc, "h"),
        20.0,
        "while the capability is off the guide's fallback runs"
    );
}

#[test]
fn shim_media_answers_follow_the_callers_features_and_change_with_them() {
    let html = "<body><div id=m></div><div id=d></div><div id=h></div></body>";
    let css = "div{height:1px}\
               @media (prefers-reduced-motion: no-preference){#m{height:10px}}\
               @media (prefers-reduced-motion: reduce){#m{height:20px}}\
               @media (prefers-color-scheme: dark){#d{height:30px}}\
               @media (hover: none){#h{height:40px}}";
    let mut doc = page(html, css);
    assert_eq!(height(&doc, "m"), 10.0);
    assert_eq!(height(&doc, "d"), 1.0);
    assert_eq!(height(&doc, "h"), 1.0);
    doc.set_media(MediaFeatures {
        motion: MotionPreference::Reduce,
        color_scheme: ColorScheme::Dark,
        hover: HoverCapability::None,
        ..MediaFeatures::default()
    })
    .expect("media");
    doc.resolve(0.1).expect("resolve");
    assert_eq!(height(&doc, "m"), 20.0);
    assert_eq!(height(&doc, "d"), 30.0);
    assert_eq!(height(&doc, "h"), 40.0);
    doc.set_media(MediaFeatures::default()).expect("media");
    doc.resolve(0.2).expect("resolve");
    assert_eq!(height(&doc, "m"), 10.0);
}

#[test]
fn shim_extracts_starting_style_and_container_rules_from_every_source() {
    let html = "<head><style>.a{opacity:1;@starting-style{opacity:0}}</style></head>\
                <body><div class=a id=a></div></body>";
    let mut doc = EngineDocument::from_html(html, EngineOptions::default()).expect("parses");
    let sheet = doc
        .add_stylesheet("@container card (min-width: 400px){.c{display:grid}}.d{color:red}")
        .expect("sheet");
    doc.resolve(0.0).expect("resolve");
    let rules = doc.css_extracted_rules();
    assert!(
        rules.iter().any(|r| r.kind == ExtractedKind::StartingStyle
            && r.styles.first().is_some_and(|s| s.selectors == [".a"])),
        "{rules:?}"
    );
    assert!(rules.iter().any(|r| matches!(
        &r.kind,
        ExtractedKind::Container { condition } if condition == "card (min-width: 400px)"
    )));
    assert_eq!(
        doc.rule_css_text(sheet, &[0]).as_deref(),
        Some(".d { color: red; }"),
        "the container rule is not in the engine's sheet"
    );
}

#[test]
fn shim_rewrites_style_elements_and_attributes_from_the_html_source() {
    let html = "<head><style>label{display:block;height:10px}\
                .f:focus-within label{height:50px}</style></head>\
                <body><div class=f><label id=l>x</label><input id=i></div>\
                <div id=s style='accent-color: red'></div></body>";
    let mut doc = EngineDocument::from_html(html, EngineOptions::default()).expect("parses");
    let i = id(&doc, "i");
    doc.set_state(i, ElementState::Focus, true).expect("focus");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(height(&doc, "l"), 50.0);
    let s = id(&doc, "s");
    assert_eq!(
        doc.attribute(s, "style").expect("reads").as_deref(),
        Some("--sparklemotion-accent-color: red")
    );
}

#[test]
fn shim_rewrites_stylesheets_a_loader_returns() {
    const SHEET: &[u8] = b"label{display:block;height:10px}.f:focus-within label{height:50px}\
                           @starting-style{.f{opacity:0}}";
    let options = EngineOptions::default()
        .with_base_url("embedded://app/index.html")
        .with_loader(EmbeddedLoader::new([("/app.css", SHEET)]));
    let html = "<head><link rel=stylesheet href=app.css></head>\
                <body><div class=f><label id=l>x</label><input id=i></div></body>";
    let mut doc = EngineDocument::from_html(html, options).expect("parses");
    let i = id(&doc, "i");
    doc.set_state(i, ElementState::Focus, true).expect("focus");
    doc.resolve(0.0).expect("resolve");
    assert_eq!(height(&doc, "l"), 50.0);
    assert!(
        doc.css_extracted_rules()
            .iter()
            .any(|r| r.kind == ExtractedKind::StartingStyle)
    );
}

#[test]
fn shim_raw_documents_get_the_css_as_written() {
    let options = EngineOptions::default().with_raw_css();
    let mut doc = EngineDocument::from_html("<body><input id=i></body>", options).expect("parses");
    let sheet = doc
        .add_stylesheet("i:focus-within{color:red}")
        .expect("sheet");
    assert_eq!(
        doc.rule_css_text(sheet, &[0]).as_deref(),
        Some("i:focus-within { color: red; }")
    );
    let i = id(&doc, "i");
    doc.set_state(i, ElementState::Focus, true).expect("focus");
    assert_eq!(
        doc.attribute(i, "data-sparklemotion-focus-within")
            .expect("reads"),
        None
    );
    assert!(
        doc.supports("(position: sticky)"),
        "the engine alone claims sticky"
    );
    assert_eq!(doc.css_capabilities(), None);
}

#[test]
fn shim_holds_the_documents_css_byte_budget_and_frees_it_on_removal() {
    let limits = Limits::default().with_limit(LimitKind::CssInputBytes, 40);
    let mut doc = EngineDocument::from_html("<p>", EngineOptions::default().with_limits(limits))
        .expect("parses");
    let first = doc.add_stylesheet(&"a{}".repeat(10)).expect("30 bytes fit");
    let refused = doc.add_stylesheet(&"b{}".repeat(5));
    assert!(
        matches!(
            refused,
            Err(EngineError::LimitExceeded {
                limit: LimitKind::CssInputBytes,
                observed: 45,
                max: 40
            })
        ),
        "{refused:?}"
    );
    doc.remove(first).expect("removes");
    doc.add_stylesheet(&"b{}".repeat(5))
        .expect("fits after the first is gone");
}

#[test]
fn shim_holds_the_documents_rewrite_budget_across_sheets() {
    let limits = Limits::default().with_limit(LimitKind::CssRewrites, 3);
    let mut doc = EngineDocument::from_html("<p>", EngineOptions::default().with_limits(limits))
        .expect("parses");
    doc.add_stylesheet("a:focus-within{}b:focus-within{}")
        .expect("sheet");
    let sheet = doc
        .add_stylesheet("c:focus-within{}d:focus-within{}")
        .expect("sheet");
    assert_eq!(
        doc.rule_css_text(sheet, &[1]).as_deref(),
        Some("d:focus-within { }"),
        "the fourth rewrite is over the budget"
    );
    let diagnostics = doc.take_css_diagnostics();
    assert!(
        diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::RewriteLimit && d.location.column == 18),
        "{diagnostics:?}"
    );
    assert!(doc.take_css_diagnostics().is_empty(), "taken once");
}

#[test]
fn shim_replacing_style_text_replaces_its_sheet() {
    let mut doc = page("<body><div id=t></div></body>", "#t{height:1px}");
    let style = doc
        .add_stylesheet("@starting-style{#t{opacity:0}}")
        .expect("sheet");
    assert_eq!(doc.css_extracted_rules().len(), 1);
    doc.set_text(
        style,
        "@media (prefers-reduced-motion: reduce){#t{height:9px}}",
    )
    .expect("replaces");
    assert!(
        doc.css_extracted_rules().is_empty(),
        "the old sheet is forgotten"
    );
    doc.set_media(MediaFeatures {
        motion: MotionPreference::Reduce,
        ..MediaFeatures::default()
    })
    .expect("media");
    doc.resolve(0.1).expect("resolve");
    assert_eq!(
        height(&doc, "t"),
        9.0,
        "the new sheet re-runs on a media change"
    );
}

#[test]
fn shim_accent_color_reads_back_as_a_computed_colour() {
    let mut doc = EngineDocument::from_html(
        "<style>form{accent-color:#ff0000}</style><form><input id=a type=checkbox></form><input id=b type=checkbox>",
        EngineOptions::default(),
    )
    .expect("parses");
    doc.resolve(0.0).expect("resolves");
    let a = doc.element_by_id("a").expect("exists");
    let b = doc.element_by_id("b").expect("exists");
    let read = |n| {
        doc.computed_style(n, "--sparklemotion-accent-color")
            .expect("reads")
    };
    assert_eq!(read(a).trim(), "rgb(255, 0, 0)", "inherited and computed");
    assert_eq!(read(b).trim(), "auto");
}

#[test]
fn computed_style_before_the_first_resolve_asks_for_one_and_does_not_poison() {
    let doc = EngineDocument::from_html("<p id=p>x</p>", EngineOptions::default()).expect("parses");
    let p = doc.element_by_id("p").expect("exists");
    assert_eq!(
        doc.computed_style(p, "color"),
        Err(
            crate::adapters::secondary::engine::EngineError::NeedsResolve {
                operation: "computed_style"
            }
        )
    );
    assert!(doc.root().is_some(), "the document is still usable");
}

/// The computed `font-variation-settings` of the element with `id`.
fn variations(doc: &EngineDocument, element: &str) -> String {
    doc.computed_style(id(doc, element), "font-variation-settings")
        .expect("computed")
}

#[test]
fn shim_optical_size_follows_the_font_size_and_author_axes_still_inherit() {
    let html = "<body><div id=box><p id=p>a <span id=big>b</span></p>\
                <h1 id=short>c</h1><em id=off>d <b id=off_child>e</b></em>\
                <i id=reset>f</i><u id=normal>g</u><s id=own>h</s></div></body>";
    let css = "body{font-size:16px}#box{font-variation-settings:\"wght\" 500}\
               #big{font-size:30px}#short{font:700 24px sans-serif}\
               #off{font-optical-sizing:none}#reset{font-variation-settings:\"wdth\" 80 !important}\
               #normal{font-variation-settings:normal}#own{font-variation-settings:\"opsz\" 9}";
    let doc = page(html, css);
    // `font-optical-sizing: auto`: the optical size is the element's own font size, and the
    // container's axes reach its descendants as inherited values do.
    assert_eq!(variations(&doc, "p"), "\"opsz\" 16, \"wght\" 500");
    assert_eq!(variations(&doc, "big"), "\"opsz\" 30, \"wght\" 500");
    // The shorthand resets the author's axes on its element, not the optical size.
    assert_eq!(variations(&doc, "short"), "\"opsz\" 24");
    // `none` drops the optical size, for the element's descendants too.
    assert_eq!(variations(&doc, "off"), "\"spkl\" 0, \"wght\" 500");
    assert_eq!(variations(&doc, "off_child"), "\"spkl\" 0, \"wght\" 500");
    assert_eq!(variations(&doc, "reset"), "\"opsz\" 16, \"wdth\" 80");
    assert_eq!(variations(&doc, "normal"), "\"opsz\" 16");
    // An author `opsz` comes after the automatic one, which Stylo then drops.
    assert_eq!(variations(&doc, "own"), "\"opsz\" 9");
}

#[test]
fn shim_optical_sizing_follows_the_cascade_through_var_shorthands_and_inline_styles() {
    let html = "<body><div id=off><p id=var>a</p><p id=back>b <span id=inner>c</span></p>\
                </div><p id=inline>d</p><p id=plain>e</p></body>";
    let css = "body{font-size:10px}:root{--o:none}#var{font-optical-sizing:var(--o)}\
               #off{font-optical-sizing:none}#back{font:12px serif}";
    let mut doc = page(html, css);
    // A value only the cascade knows, which the shim cannot rewrite from the source.
    assert_eq!(variations(&doc, "var"), "\"spkl\" 0");
    // The shorthand resets `font-optical-sizing` to `auto` under a `none` ancestor, and its
    // descendants inherit that.
    assert_eq!(variations(&doc, "back"), "\"opsz\" 12");
    assert_eq!(variations(&doc, "inner"), "\"opsz\" 12");
    // Only where the value changes from the parent's is an element marked.
    let inner = id(&doc, "inner");
    assert_eq!(
        doc.attribute(inner, "data-sparklemotion-opsz")
            .expect("reads"),
        None
    );

    let inline = id(&doc, "inline");
    doc.set_style_property(inline, "font-optical-sizing", "none")
        .expect("valid");
    doc.set_style_property(inline, "font-variation-settings", "\"wght\" 600")
        .expect("valid");
    doc.resolve(0.1).expect("resolve");
    assert_eq!(variations(&doc, "inline"), "\"spkl\" 0, \"wght\" 600");
    doc.remove_style_property(inline, "font-optical-sizing")
        .expect("removes");
    doc.remove_style_property(inline, "font-variation-settings")
        .expect("removes");
    doc.resolve(0.2).expect("resolve");
    assert_eq!(variations(&doc, "inline"), "\"opsz\" 10");
    assert_eq!(
        doc.attribute(inline, "data-sparklemotion-opsz")
            .expect("reads"),
        None
    );

    // An inline `font` shorthand resets the author's axes as a stylesheet one does.
    let plain = id(&doc, "plain");
    doc.set_style_property(plain, "font-variation-settings", "\"wght\" 300")
        .expect("valid");
    doc.set_style_property(plain, "font", "14px serif")
        .expect("valid");
    doc.resolve(0.3).expect("resolve");
    assert_eq!(variations(&doc, "plain"), "\"opsz\" 14");
}

#[test]
fn shim_removing_a_moved_inline_property_removes_its_custom_property() {
    let mut doc = page("<body><input type=checkbox id=c></body>", "");
    let node = id(&doc, "c");
    doc.set_style_property(node, "accent-color", "red")
        .expect("valid");
    doc.resolve(0.1).expect("resolve");
    assert_eq!(
        doc.computed_style(node, "--sparklemotion-accent-color")
            .expect("computed"),
        "rgb(255, 0, 0)"
    );
    doc.remove_style_property(node, "accent-color")
        .expect("removes");
    doc.resolve(0.2).expect("resolve");
    assert_eq!(
        doc.computed_style(node, "--sparklemotion-accent-color")
            .expect("computed"),
        "auto"
    );
}
