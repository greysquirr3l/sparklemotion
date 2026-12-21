//! Expansion snapshots. Each case is one example from the proposal's
//! feature list; the checked-in file under `snapshots/` is the pretty-printed
//! expansion. Set `SPARKLEMOTION_BLESS=1` to rewrite the files after an intended change.

use std::path::PathBuf;

use proc_macro2::TokenStream;
use quote::quote;

use crate::{expand, expand_document};

fn pretty(source: &str) -> Result<String, String> {
    pretty_with(source, expand)
}

fn pretty_with(source: &str, expand: fn(TokenStream) -> TokenStream) -> Result<String, String> {
    let input: TokenStream = source.parse().map_err(|e| format!("lex error: {e}"))?;
    let expanded = expand(input);
    let file = syn3::parse2::<syn3::File>(quote! {
        fn snapshot() {
            let _ = #expanded;
        }
    })
    .map_err(|e| format!("expansion does not parse: {e}"))?;
    Ok(prettyplease::unparse(&file))
}

fn check(name: &str, source: &str) -> Result<(), String> {
    compare(name, &pretty(source)?)
}

fn compare(name: &str, actual: &str) -> Result<(), String> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("snapshots")
        .join(format!("{name}.rs.txt"));
    if std::env::var("SPARKLEMOTION_BLESS").is_ok_and(|v| v == "1") {
        std::fs::write(&path, actual).map_err(|e| format!("write {}: {e}", path.display()))?;
        return Ok(());
    }
    let expected = std::fs::read_to_string(&path).map_err(|e| {
        format!(
            "read {} (run with SPARKLEMOTION_BLESS=1): {e}",
            path.display()
        )
    })?;
    if expected == actual {
        Ok(())
    } else {
        Err(format!(
            "snapshot {name} differs\n--- expected\n{expected}\n--- actual\n{actual}"
        ))
    }
}

macro_rules! snapshot {
    ($name:ident, $source:literal) => {
        #[test]
        fn $name() -> Result<(), String> {
            check(stringify!($name), $source)
        }
    };
}

snapshot!(intrinsic_div, "<div />");
snapshot!(intrinsic_svg, r#"<svg path="icons/check.svg" flex />"#);
snapshot!(intrinsic_img, r#"<img source={"logo.png"} size_full />"#);
snapshot!(intrinsic_text, r#"<text>"hello"</text>"#);
snapshot!(
    intrinsic_text_braced,
    r#"<text id={"greeting"}>{name}</text>"#
);

snapshot!(attr_flag, "<div flex />");
snapshot!(attr_braced_value, "<div gap={px(4.)} />");
snapshot!(attr_call_form, "<div when(enabled, |this| this.flex()) />");
snapshot!(attr_literal_value, r"<div opacity=0.5 />");
snapshot!(
    attr_order_is_source_order,
    r#"<div flex id={"row"} on_click(|_, _, _| {}) />"#
);

snapshot!(children_literal, r#"<div>"hello"</div>"#);
snapshot!(
    children_nested,
    r#"<div flex_col><div>"a"</div><div>"b"</div></div>"#
);
snapshot!(children_braced, "<div>{label}{count.to_string()}</div>");
snapshot!(
    children_if_else,
    r#"<div>{if open { <div>"open"</div> } else { "closed" }}</div>"#
);
snapshot!(
    children_if_let_else_if,
    r#"<div>{if let Some(name) = user { {name} } else if guest { "guest" } else { "nobody" }}</div>"#
);
snapshot!(
    children_for,
    r"<div>{for item in items { <div key={item.id}>{item.title}</div> }}</div>"
);

snapshot!(dynamic_self_closing, "<@{view} />");
snapshot!(dynamic_with_attrs, "<@{view} flex>\"inside\"</@>");
snapshot!(dynamic_keyed, "<@{view} key={id} />");
snapshot!(key_on_intrinsic, r"<div key={7_u64} flex />");
snapshot!(
    dynamic_scopes_differ_by_location,
    "<div><@{first} /><@{second} /></div>"
);

snapshot!(
    proposal_intrinsics,
    r#"<div flex flex_col gap_2>
        <text>{format!("Count: {count}")}</text>
        <svg path={"icons/add.svg"} />
        <img source={image_source} object_fit={ObjectFit::Cover} />
    </div>"#
);
snapshot!(
    proposal_fluent_attributes,
    r#"<div id={"button"} flex bg={background} on_mouse_down(MouseButton::Left, handler) />"#
);
snapshot!(
    proposal_conditional_children,
    r"<div>
        {if let Some(hint) = hint { <text>{hint}</text> } else { <div /> }}
        {for row in rows { <div key={row.id}><text>{row.label}</text></div> }}
    </div>"
);
snapshot!(
    proposal_expansion_model_input,
    r#"<div flex>
        {if show_details {
            <text>{details}</text>
        } else {
            "No details"
        }}
    </div>"#
);
snapshot!(
    proposal_dynamic_component,
    r#"<@{Button::new("save")} label={"Save"} disabled={is_disabled} />"#
);
snapshot!(
    proposal_component_child,
    r#"<div>{Button::new("save")}</div>"#
);

macro_rules! document_snapshot {
    ($name:ident, $source:literal) => {
        #[test]
        fn $name() -> Result<(), String> {
            compare(stringify!($name), &pretty_with($source, expand_document)?)
        }
    };
}

document_snapshot!(
    document_elements_attributes_and_text,
    r#"<p class="lead" data-user-id={id} hidden>"Hello, " {name}</p>"#
);
document_snapshot!(
    document_void_elements_and_flags,
    r#"<input type="checkbox" checked={done} disabled><br><hr />"#
);
document_snapshot!(
    document_style_block,
    r#"<style>"p { color: teal }"</style><my-card>"custom"</my-card>"#
);
document_snapshot!(
    document_event_handlers,
    r#"<button on:click={|_, _, _| {}} on:submit={save}>"Save"</button>"#
);
document_snapshot!(
    document_if_and_for,
    r#"<ul>{for item in items { <li>{item}</li> }}</ul>{if open { <p>"open"</p> } else if busy { "busy" } else {}}"#
);
document_snapshot!(document_unknown_tag_warns, r#"<blink>"old"</blink>"#);
document_snapshot!(
    document_native_view_slot,
    r#"<nav>"Files"</nav><@{editor} />"#
);

/// The message of the `compile_error!` a document input expands to.
fn document_error(source: &str) -> String {
    let input: TokenStream = source.parse().expect("lexes");
    let expanded = expand_document(input).to_string();
    assert!(
        expanded.contains("compile_error"),
        "{source} expanded without an error: {expanded}"
    );
    expanded
}

#[test]
fn document_reports_malformed_css_and_bad_markup() {
    let cases = [
        (
            r#"<style>"p { color: teal"</style>"#,
            "this `{` is never closed",
        ),
        (
            r#"<style>"p { color }"</style>"#,
            "expected `:` after `color`",
        ),
        (
            r#"<div style="color red"></div>"#,
            "expected `:` after `color`",
        ),
        (r"<style><p /></style>", "`<style>` holds CSS"),
        ("<script></script>", "documents run no scripts"),
        ("<body></body>", "the content of"),
        ("<Div></Div>", "lower case"),
        ("<div on:hover={f}></div>", "unknown event `on:hover`"),
        ("<div on:click></div>", "takes a handler"),
        (r#"<div class="a" class="b"></div>"#, "duplicate `class`"),
        ("<div key={k}></div>", "goes on the one element"),
        (
            "<ul>{for i in xs { <li key></li> }}</ul>",
            "`key` needs a value",
        ),
        ("<div flex(1)></div>", "native `html!` syntax"),
        ("<div></span>", "mismatched closing tag"),
        (
            "<p>\"a\"</p></div>",
            "closing tag without a matching opening tag",
        ),
        (r"<textarea><b /></textarea>", "holds text only"),
        ("<@{view}>\"child\"</@>", "has no children"),
        ("<@{view} name=\"x\" />", "names its slot after the view"),
    ];
    for (source, expected) in cases {
        let error = document_error(source);
        assert!(error.contains(expected), "{source}: {error}");
    }
}

#[test]
fn document_css_macro_passes_good_css_through_and_refuses_bad_css() {
    let good: TokenStream = r#""a { color: teal }""#.parse().expect("lexes");
    assert_eq!(
        crate::expand_css(good).to_string(),
        r#""a { color: teal }""#
    );
    let bad: TokenStream = r#""a { color: teal""#.parse().expect("lexes");
    assert!(crate::expand_css(bad).to_string().contains("never closed"));
    let not_a_string: TokenStream = "a".parse().expect("lexes");
    assert!(
        crate::expand_css(not_a_string)
            .to_string()
            .contains("one string literal")
    );
}
document_snapshot!(
    document_keyed_for,
    r"<ul>{for item in items { <li key={item.id} class={item.tone}>{item.title}</li> }}</ul>"
);
