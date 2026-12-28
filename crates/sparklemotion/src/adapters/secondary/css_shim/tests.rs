//! Tests of the shim on its own. Tests that need the engine (a rewritten selector matching, a
//! moved property cascading) are in `engine::tests::shim`.
#![expect(
    clippy::literal_string_with_formatting_args,
    reason = "inline CSS such as `a{}` looks like a format argument"
)]

mod fixtures;
mod props;

use super::*;

fn shim(css: &str) -> Shimmed {
    shim_stylesheet(css, ShimEnvironment::default(), &ShimLimits::default()).expect("shims")
}

fn shim_with(css: &str, env: ShimEnvironment) -> Shimmed {
    shim_stylesheet(css, env, &ShimLimits::default()).expect("shims")
}

/// The environment of a quirks-mode document.
fn quirks() -> ShimEnvironment {
    ShimEnvironment {
        quirks: true,
        ..ShimEnvironment::default()
    }
}

fn reduced() -> ShimEnvironment {
    ShimEnvironment {
        media: ShimMedia {
            motion: MotionPreference::Reduce,
            ..ShimMedia::default()
        },
        ..ShimEnvironment::default()
    }
}

#[test]
fn shim_leaves_css_with_nothing_to_rewrite_byte_identical() {
    for css in [
        "",
        "a{color:red}",
        "@import url(x.css) screen;\n/* :focus-within in a comment */\np { content: \":focus-within\" }",
        ".a:hover > .b::before, :is(.c, .d):not(.e) { margin: 0 auto !important }",
        "@media (min-width: 600px) and (orientation: landscape) { .x { display: grid } }",
        "@supports (display: grid) and selector(:has(a)) { .y { gap: 1rem } }",
        "@font-face { font-family: X; src: url(\"x.woff2\") format(\"woff2\"); unicode-range: U+0-7F }",
        "@keyframes spin { from { rotate: 0deg } to { rotate: 360deg } }",
        ".n { color: red; &:hover { color: blue } .m & { color: green } }",
        "@layer base, theme; @layer base { html { color: CanvasText } }",
        "  \n\t /* only a comment */ ",
        "a { --x: { not: a block }; --y: ; }",
        "a{b:c}}}{{]]))",
    ] {
        let out = shim(css);
        assert_eq!(out.css, css, "{css}");
        assert_eq!(out.rewrites, 0, "{css}");
        assert!(out.extracted.is_empty(), "{css}");
    }
}

/// The quirks-mode rules: a length without a unit and a colour without a hash are read as
/// values in quirks mode (the quirks standard, §3.1 and §3.2).
#[test]
fn in_quirks_mode_a_length_without_a_unit_is_read_in_pixels() {
    let env = quirks();
    let cases = [
        ("div{width:10}", "div{width:10px}"),
        ("div{height:1.5}", "div{height:1.5px}"),
        ("div{margin:10 20}", "div{margin:10px 20px}"),
        ("div{font-size:12}", "div{font-size:12px}"),
        ("div{text-indent:10}", "div{text-indent:10px}"),
        ("div{width:-10}", "div{width:-10px}"),
    ];
    for (css, want) in cases {
        assert_eq!(shim_with(css, env).css, want, "{css}");
    }
}

#[test]
fn a_length_without_a_unit_is_left_alone_in_standards_mode() {
    assert_eq!(shim("div{width:10}").css, "div{width:10}");
}

#[test]
fn in_quirks_mode_a_colour_without_a_hash_is_read_as_a_colour() {
    let env = quirks();
    assert_eq!(shim_with("div{color:f00}", env).css, "div{color:#f00}");
    assert_eq!(
        shim_with("div{color:FF0000}", env).css,
        "div{color:#FF0000}"
    );
    assert_eq!(
        shim_with("div{background-color:f00}", env).css,
        "div{background-color:#f00}"
    );
    assert_eq!(
        shim_with("div{border-color:f00}", env).css,
        "div{border-color:#f00}"
    );
    assert_eq!(
        shim_with("div{color:f00 !important}", env).css,
        "div{color:#f00 !important}"
    );
}

#[test]
fn in_quirks_mode_a_colour_that_starts_with_a_digit_is_read_as_a_number() {
    // Chrome reads a value that starts with a digit as the number of a colour, where a name
    // of three or six digits is a colour the way #f00 is one.
    let env = quirks();
    assert_eq!(shim_with("div{color:00f}", env).css, "div{color:#00000f}");
    assert_eq!(shim_with("div{color:0}", env).css, "div{color:#000000}");
    assert_eq!(shim_with("div{color:1234}", env).css, "div{color:#001234}");
    assert_eq!(
        shim_with("div{background-color:0abc}", env).css,
        "div{background-color:#000abc}"
    );
}

#[test]
fn the_quirks_mode_rules_leave_the_values_they_do_not_apply_to_alone() {
    let env = quirks();
    for css in [
        "div{color:red}",
        "div{color:f00f}",
        "div{color:abcde}",
        "div{color:12g}",
        "div{width:10px}",
        "div{width:50%}",
        "div{line-height:1.5}",
        "div{gap:10}",
        "div{width:calc(10 + 5)}",
    ] {
        assert_eq!(shim_with(css, env).css, css, "{css}");
    }
}

#[test]
fn shim_rewrites_the_guides_selectors_to_mirror_attributes() {
    let cases = [
        (
            ".field:focus-within label{}",
            ".field[data-sparklemotion-focus-within] label{}",
        ),
        (
            ".field:has(input:not(:placeholder-shown)) label{}",
            ".field:has(input:not([data-sparklemotion-placeholder-shown])) label{}",
        ),
        (
            ".split:has(+ :popover-open) .chev{}",
            ".split:has(+ [data-sparklemotion-popover-open]) .chev{}",
        ),
        (
            ":is(.a:focus-visible, .b:user-invalid) {}",
            ":is(.a[data-sparklemotion-focus-visible], .b[data-sparklemotion-user-invalid]) {}",
        ),
        (
            "details:OPEN > summary, input:user-valid {}",
            "details[data-sparklemotion-open] > summary, input[data-sparklemotion-user-valid] {}",
        ),
        (
            ".card { color: red; &:focus-within { color: blue } .x:focus-visible & {} }",
            ".card { color: red; &[data-sparklemotion-focus-within] { color: blue } .x[data-sparklemotion-focus-visible] & {} }",
        ),
        (
            "@media (min-width: 1px) { @supports (display: grid) { a:focus-within{} } }",
            "@media (min-width: 1px) { @supports (display: grid) { a[data-sparklemotion-focus-within]{} } }",
        ),
        (
            "li:nth-child(2n of :focus-within) {}",
            "li:nth-child(2n of [data-sparklemotion-focus-within]) {}",
        ),
        (
            r"a:focus\-within {}",
            "a[data-sparklemotion-focus-within] {}",
        ),
    ];
    for (css, want) in cases {
        assert_eq!(shim(css).css, want, "{css}");
    }
}

/// Minified CSS puts a block right against the next token (`){`, `]:`, `);`). The parser's
/// offset stays inside a block until it is read through, so each of these once cut a span short.
#[test]
fn shim_finds_spans_in_minified_css_where_blocks_touch_the_next_token() {
    let f = conditions::MEDIA_FALSE;
    let s = conditions::SUPPORTS_FALSE;
    let cases = [
        (
            "#t{height:1px}@media (prefers-reduced-motion: reduce){#t{height:50px}}".to_owned(),
            format!("#t{{height:1px}}@media {f}{{#t{{height:50px}}}}"),
        ),
        (
            "a:is(.x):focus-within{}[data-x]:focus-visible{}".to_owned(),
            "a:is(.x)[data-sparklemotion-focus-within]{}[data-x][data-sparklemotion-focus-visible]{}".to_owned(),
        ),
        (
            ".t{top:anchor(bottom);left:calc(1px)}".to_owned(),
            ".t{--sparklemotion-top:anchor(bottom);left:calc(1px)}".to_owned(),
        ),
        (
            "@supports selector(:popover-open){a{}}@supports (position:sticky){b{}}".to_owned(),
            format!("@supports {s}{{a{{}}}}@supports {s}{{b{{}}}}"),
        ),
        (
            "@font-face{src:url(x.woff)}@starting-style{.a{opacity:0}}.b{}".to_owned(),
            "@font-face{src:url(x.woff)}.b{}".to_owned(),
        ),
        (
            ".a{x:url(a)}@container (min-width:1px){.c{}}.d:focus-within{}".to_owned(),
            ".a{x:url(a)}.d[data-sparklemotion-focus-within]{}".to_owned(),
        ),
        (
            ".b{opacity:1;@starting-style{opacity:var(--o)}}".to_owned(),
            ".b{opacity:1;}".to_owned(),
        ),
    ];
    for (css, want) in cases {
        assert_eq!(shim(&css).css, want, "{css}");
    }
    let out = shim(".b{opacity:1;@starting-style{opacity:var(--o);translate:calc(1px + 2px)}}");
    let style = out
        .extracted
        .first()
        .and_then(|r| r.styles.first())
        .expect("declarations");
    let values: Vec<_> = style
        .declarations
        .iter()
        .map(|d| d.value.as_str())
        .collect();
    assert_eq!(values, ["var(--o)", "calc(1px + 2px)"]);
}

#[test]
fn shim_leaves_pseudo_elements_strings_and_declarations_alone() {
    for css in [
        "input::placeholder-shown {}",
        "a[title=':focus-within'] {}",
        "a { content: ':open'; grid-area: a / b }",
        "a { x:open }",
        "@supports not selector(:hover) {}",
    ] {
        assert_eq!(shim(css).css, css, "{css}");
    }
}

#[test]
fn shim_moves_dropped_properties_and_anchor_values_to_custom_properties() {
    let cases = [
        (
            ".f { accent-color: #415f91 }",
            ".f { --sparklemotion-accent-color: #415f91 }",
        ),
        (
            ".f { Field-Sizing: content; color: red }",
            ".f { --sparklemotion-field-sizing: content; color: red }",
        ),
        (
            ".t { top: anchor(bottom); left: 0 }",
            ".t { --sparklemotion-top: anchor(bottom); left: 0 }",
        ),
        (
            ".t { min-width: calc(anchor-size(width) + 2px) !important }",
            ".t { --sparklemotion-min-width: calc(anchor-size(width) + 2px) !important }",
        ),
        (
            ".h { scroll-timeline-name: --h; .x { animation-range: entry 0% exit 100% } }",
            ".h { --sparklemotion-scroll-timeline-name: --h; .x { --sparklemotion-animation-range: entry 0% exit 100% } }",
        ),
        (
            "@keyframes k { to { text-wrap: balance } }",
            "@keyframes k { to { --sparklemotion-text-wrap: balance } }",
        ),
    ];
    for (css, want) in cases {
        assert_eq!(shim(css).css, want, "{css}");
    }
    let inline = shim_declarations(
        "anchor-name: --a; position-anchor: --a; top: 1px",
        ShimEnvironment::default(),
        &ShimLimits::default(),
    )
    .expect("shims");
    assert_eq!(
        inline.css,
        "--sparklemotion-anchor-name: --a; --sparklemotion-position-anchor: --a; top: 1px"
    );
}

#[test]
fn shim_registers_every_moved_property_with_its_inheritance() {
    let css = registration_css();
    assert!(css.contains(
        "@property --sparklemotion-accent-color{syntax:\"auto | <color>\";inherits:true;initial-value:auto}"
    ));
    assert!(css.contains("@property --sparklemotion-appearance{syntax:\"*\";inherits:false}"));
    assert!(css.contains("@property --sparklemotion-field-sizing{syntax:\"*\";inherits:false}"));
    assert!(css.contains("@property --sparklemotion-top{syntax:\"*\";inherits:false}"));
    assert!(css.contains("@property --sparklemotion-text-wrap{syntax:\"*\";inherits:true}"));
    assert!(
        css.contains(
            "@property --sparklemotion-font-variation-settings{syntax:\"*\";inherits:true}"
        )
    );
    assert!(css.contains("@property --sparklemotion-opsz{syntax:\"*\";inherits:true}"));
}

#[test]
fn shim_moves_placeholder_rules_onto_the_field() {
    let out = shim(
        ".f::placeholder{color:red;font-style:italic}\
         input::-webkit-input-placeholder{color:blue}p{color:green}",
    );
    assert_eq!(
        out.css,
        ".f{--sparklemotion-placeholder-color:red;--sparklemotion-placeholder-font-style:italic}\
         input{--sparklemotion-placeholder-color:blue}p{color:green}"
    );
    assert!(registration_css().contains(
        "@property --sparklemotion-placeholder-color{syntax:\"auto | <color>\";inherits:false;initial-value:auto}"
    ));
}

/// `boxes` repeated to the length the shim pads `background-clip` to beside a clip to text.
fn padded(boxes: &[&str]) -> String {
    boxes
        .iter()
        .cycle()
        .take(super::CLIP_TEXT_LAYERS)
        .copied()
        .collect::<Vec<_>>()
        .join(",")
}

#[test]
fn shim_moves_background_clip_text_and_pads_the_real_property() {
    let out = shim(
        "h1{-webkit-background-clip:text;background-clip:text!important}\
         p{background-clip:padding-box,text}a{background-clip:border-box}\
         b{background:linear-gradient(red,blue)}",
    );
    let all = padded(&["border-box"]);
    let second = padded(&["padding-box", "border-box"]);
    assert_eq!(
        out.css,
        format!(
            "h1{{background-clip:{all};--sparklemotion-background-clip:text;\
             background-clip:{all}!important;--sparklemotion-background-clip:text!important}}\
             p{{background-clip:{second};--sparklemotion-background-clip:border-box,text}}\
             a{{background-clip:border-box}}b{{background:linear-gradient(red,blue)}}"
        )
    );
    assert!(out.features.contains(ShimFeature::BackgroundClipText));
    assert!(
        !shim("a{background-clip:content-box}")
            .features
            .contains(ShimFeature::BackgroundClipText)
    );
    // A declaration that does not clip to text is left alone, so a sheet without one passes
    // through unchanged.
    assert_eq!(
        shim("b{background:red;background-clip:padding-box}").rewrites,
        0
    );
}

#[test]
fn shim_reads_text_in_the_background_shorthand_layer_by_layer() {
    let out = shim(
        "h1{background:url(text.png) text,linear-gradient(red,blue) padding-box}\
         h2{background:TEXT linear-gradient(red,blue)!important}",
    );
    let h1 = padded(&["border-box", "padding-box"]);
    let h2 = padded(&["border-box"]);
    assert_eq!(
        out.css,
        format!(
            "h1{{background:url(text.png) ,linear-gradient(red,blue) padding-box;\
             background-clip:{h1};--sparklemotion-background-clip:text,border-box}}\
             h2{{background: linear-gradient(red,blue)!important;\
             background-clip:{h2}!important;--sparklemotion-background-clip:text!important}}"
        )
    );
    assert!(out.features.contains(ShimFeature::BackgroundClipText));
}

#[test]
fn a_sheet_that_never_clips_to_text_leaves_its_background_shorthands_alone() {
    let css = "a{background:red}b{background:url(text.png),linear-gradient(text,red)}";
    let out = shim(css);
    assert_eq!(out.css, css);
    assert!(!out.features.contains(ShimFeature::BackgroundClipText));
    assert!(
        registration_css()
            .contains("@property --sparklemotion-background-clip{syntax:\"*\";inherits:false}")
    );
}

#[test]
fn shim_routes_font_variations_through_the_optical_size_rule() {
    let out = shim(
        "a{font-variation-settings:\"wght\" 300}b{font-variation-settings:normal!important}\
         i{font-optical-sizing:none}u{font-optical-sizing:auto}s{font-optical-sizing:var(--x)}\
         p{font:12px serif}",
    );
    // `font-optical-sizing` stays for Stylo to cascade; the engine mirrors what it computes.
    assert_eq!(
        out.css,
        format!(
            "a{{--sparklemotion-font-variation-settings:\"wght\" 300}}\
             b{{--sparklemotion-font-variation-settings:initial!important}}\
             i{{font-optical-sizing:none}}u{{font-optical-sizing:auto}}s{{font-optical-sizing:var(--x)}}\
             p{{font:12px serif;--sparklemotion-font-variation-settings:initial;\
             font-variation-settings:{}}}",
            super::properties::COMPOSED_VARIATIONS
        )
    );
    assert!(out.features.contains(ShimFeature::OpticalSizing));
    assert!(
        !shim("p{font:12px serif}")
            .features
            .contains(ShimFeature::OpticalSizing)
    );
    assert_eq!(
        moved_property("Font-Variation-Settings", "\"wght\" 1").as_deref(),
        Some("--sparklemotion-font-variation-settings")
    );
}

#[test]
fn shim_answers_supports_from_the_capability_table() {
    let today = Capabilities::default();
    let f = conditions::SUPPORTS_FALSE;
    let t = conditions::SUPPORTS_TRUE;
    let cases = [
        // The engine parses these and says true, which is now honest: its answer stands.
        (
            "(animation-timeline: scroll())",
            "(animation-timeline: scroll())".to_owned(),
        ),
        (
            "(animation-timeline: view())",
            "(animation-timeline: view())".to_owned(),
        ),
        ("(scroll-timeline-name: --s)", t.to_owned()),
        ("(animation-range: entry 0% exit 100%)", t.to_owned()),
        (
            "(animation-timeline: auto)",
            "(animation-timeline: auto)".to_owned(),
        ),
        ("(accent-color: red)", t.to_owned()),
        ("(field-sizing: content)", t.to_owned()),
        ("(position: sticky)", f.to_owned()),
        ("(position: -webkit-sticky)", f.to_owned()),
        ("(counter-increment: c)", f.to_owned()),
        ("(top: anchor(bottom))", f.to_owned()),
        ("(container-type: inline-size)", f.to_owned()),
        (
            "selector(:focus-visible)",
            "selector([data-sparklemotion-focus-visible])".to_owned(),
        ),
        (
            "selector(:focus-within)",
            "selector([data-sparklemotion-focus-within])".to_owned(),
        ),
        ("selector(:popover-open)", f.to_owned()),
        ("selector(:popover-open, :focus-within)", f.to_owned()),
        (
            "selector(:user-valid, :focus-within)",
            "selector([data-sparklemotion-user-valid], [data-sparklemotion-focus-within])"
                .to_owned(),
        ),
        (
            "not (display: grid) or ((position: sticky) and (display: flex))",
            format!("not (display: grid) or ({f} and (display: flex))"),
        ),
        ("(display: flex)", "(display: flex)".to_owned()),
    ];
    for (condition, want) in cases {
        assert_eq!(
            shim_supports_condition(condition, today),
            want,
            "{condition}"
        );
    }
    let earlier = today.with(Capability::AccentColor, false);
    assert_eq!(shim_supports_condition("(accent-color: red)", earlier), f);
    let before = today.with(Capability::ScrollDrivenAnimations, false);
    assert_eq!(
        shim_supports_condition("(animation-timeline: scroll())", before),
        f
    );
    let later = today.with(Capability::PositionSticky, true);
    // The engine parses `position: sticky`, so once it works the engine's answer stands.
    assert_eq!(
        shim_supports_condition("(position: sticky)", later),
        "(position: sticky)"
    );
}

#[test]
fn shim_rewrites_supports_rules_in_stylesheets() {
    let css = "@supports (container-type: inline-size) { .h { animation: a } }\
               @supports not (container-type: inline-size) { .h { position: fixed } }";
    let out = shim(css);
    assert_eq!(
        out.css,
        "@supports (not (display: block)) { .h { animation: a } }\
         @supports not (not (display: block)) { .h { position: fixed } }"
    );
    assert!(!out.media_dependent);
}

#[test]
fn shim_answers_motion_scheme_and_hover_media_from_the_caller() {
    let css = "@media (prefers-reduced-motion: no-preference) { a{} }\
               @media screen and (prefers-reduced-motion: reduce), print { b{} }\
               @media (prefers-reduced-motion) { c{} }\
               @media (prefers-color-scheme: dark) { d{} }\
               @media (hover: none) or (min-width: 900px) { e{} }\
               @media (prefers-reduced-motion: sideways) { f{} }";
    let t = conditions::MEDIA_TRUE;
    let f = conditions::MEDIA_FALSE;
    let normal = shim(css);
    assert!(normal.media_dependent);
    assert_eq!(
        normal.css,
        format!(
            "@media {t} {{ a{{}} }}\
             @media screen and {f}, print {{ b{{}} }}\
             @media {f} {{ c{{}} }}\
             @media {f} {{ d{{}} }}\
             @media {f} or (min-width: 900px) {{ e{{}} }}\
             @media (prefers-reduced-motion: sideways) {{ f{{}} }}"
        )
    );
    let reduce = shim_with(css, reduced());
    assert!(reduce.css.starts_with(&format!(
        "@media {f} {{ a{{}} }}@media screen and {t}, print {{ b{{}} }}@media {t} {{ c{{}} }}"
    )));
}

#[test]
fn shim_extracts_starting_style_and_container_rules_with_their_contents() {
    let css = "@media (min-width: 10px) {\n  @starting-style { .a:focus-within { opacity: 0 } }\n}\n\
               .b { opacity: 1; @starting-style { opacity: 0; translate: 0 10px !important } }\n\
               @container card (min-width: 400px) { .c { display: grid } }\n.d{}";
    let out = shim(css);
    assert_eq!(
        out.css,
        "@media (min-width: 10px) {\n  \n}\n.b { opacity: 1;  }\n\n.d{}"
    );
    assert_eq!(out.extracted.len(), 3);
    let [first, second, third] = out.extracted.as_slice() else {
        panic!("three rules");
    };
    assert_eq!(first.kind, ExtractedKind::StartingStyle);
    assert_eq!(
        first.conditions,
        vec!["@media (min-width: 10px)".to_owned()]
    );
    assert_eq!(
        (first.location.line, first.location.column),
        (2, 3),
        "the at-keyword's place in the original text"
    );
    let style = first.styles.first().expect("a rule");
    assert_eq!(
        style.selectors,
        vec![".a[data-sparklemotion-focus-within]".to_owned()]
    );
    assert_eq!(style.declarations.len(), 1);

    assert_eq!(second.kind, ExtractedKind::StartingStyle);
    let style = second.styles.first().expect("declarations");
    assert_eq!(style.selectors, vec![".b".to_owned()]);
    assert_eq!(
        style.declarations,
        vec![
            ExtractedDeclaration {
                name: "opacity".into(),
                value: "0".into(),
                important: false
            },
            ExtractedDeclaration {
                name: "translate".into(),
                value: "0 10px".into(),
                important: true
            },
        ]
    );

    assert_eq!(
        third.kind,
        ExtractedKind::Container {
            condition: "card (min-width: 400px)".into()
        }
    );
    assert_eq!(third.location.line, 5);
    assert_eq!(
        third.styles.first().map(|s| s.selectors.clone()),
        Some(vec![".c".to_owned()])
    );
}

#[test]
fn shim_reports_unparseable_rules_at_their_original_place_and_passes_them_through() {
    let css = "a{}\n\n  b:focus-within ) {}\nc:focus-within{}";
    let out = shim(css);
    assert_eq!(
        out.css,
        "a{}\n\n  b:focus-within ) {}\nc[data-sparklemotion-focus-within]{}"
    );
    let d = out.diagnostics.first().expect("a diagnostic");
    assert_eq!(d.kind, DiagnosticKind::UnparseableRule);
    assert_eq!((d.location.line, d.location.column), (3, 3));
}

#[test]
fn shim_stops_rewriting_at_the_rewrite_limit_and_says_where() {
    let css = "a:focus-within{}\nb:focus-within{}\nc:focus-within{}";
    let limits = ShimLimits {
        max_rewrites: 2,
        ..ShimLimits::default()
    };
    let out = shim_stylesheet(css, ShimEnvironment::default(), &limits).expect("shims");
    assert_eq!(
        out.css,
        "a[data-sparklemotion-focus-within]{}\nb[data-sparklemotion-focus-within]{}\nc:focus-within{}"
    );
    assert_eq!(out.rewrites, 2);
    let d = out.diagnostics.first().expect("a diagnostic");
    assert_eq!(d.kind, DiagnosticKind::RewriteLimit);
    assert_eq!(d.location.line, 3);
}

#[test]
fn shim_refuses_input_over_the_size_limit() {
    let limits = ShimLimits {
        max_input_bytes: 4,
        ..ShimLimits::default()
    };
    assert_eq!(
        shim_stylesheet("a{b:c}", ShimEnvironment::default(), &limits),
        Err(ShimError::InputTooLarge {
            observed: 6,
            max: 4
        })
    );
}

#[test]
fn shim_passes_blocks_past_the_nesting_cap_through() {
    let depth = 200;
    let css = format!(
        "{}a:focus-within{{}}{}",
        ".x{".repeat(depth),
        "}".repeat(depth)
    );
    let out = shim(&css);
    assert_eq!(out.css, css);
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::NestingLimit)
    );
}

#[test]
fn shim_moved_property_and_mirror_attribute_agree_with_the_walk() {
    assert_eq!(
        moved_property("Accent-Color", "red").as_deref(),
        Some("--sparklemotion-accent-color")
    );
    assert_eq!(moved_property("--accent-color", "red"), None);
    assert_eq!(
        mirror_attribute("focus-visible"),
        Some("data-sparklemotion-focus-visible")
    );
    assert_eq!(mirror_attribute("::before"), None);
}

#[test]
fn shim_cache_keys_on_the_media_features() {
    let mut cache = ShimCache::default();
    let css = "@media (prefers-reduced-motion: reduce) { a{} }";
    let limits = ShimLimits::default();
    let normal = cache
        .stylesheet(css, ShimEnvironment::default(), &limits)
        .expect("shims");
    let reduce = cache.stylesheet(css, reduced(), &limits).expect("shims");
    assert_ne!(normal.css, reduce.css);
    let normal_again = cache
        .stylesheet(css, ShimEnvironment::default(), &limits)
        .expect("shims");
    assert!(std::sync::Arc::ptr_eq(&normal, &normal_again));
    assert_eq!(cache.len(), 2);
}

#[test]
fn source_location_counts_lines_and_characters() {
    let text = "ab\nçd\nef";
    let at = |offset| {
        let l = SourceLocation::of(text, offset);
        (l.line, l.column)
    };
    assert_eq!(at(0), (1, 1));
    assert_eq!(at(3), (2, 1));
    assert_eq!(at(5), (2, 2), "ç is one character of two bytes");
    assert_eq!(at(4), (2, 1), "inside a character moves back to its start");
    assert_eq!(at(999), (3, 3));
}
