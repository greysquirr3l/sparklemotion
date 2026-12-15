//! Rules for document-mode elements: which tags exist, which hold no children, what `on:`
//! names mean, and the CSS in `<style>` and `style`.

use proc_macro2::Span;
use syn::{Expr, ExprLit, Lit};

use crate::ast::{Attr, AttrForm, Element, Kind, Node};
use crate::css_check::{CssKind, check};

/// The elements of the HTML standard, and the lower-case SVG elements an inline `<svg>` holds.
const ELEMENTS: &[&str] = &[
    "a",
    "abbr",
    "address",
    "area",
    "article",
    "aside",
    "audio",
    "b",
    "base",
    "bdi",
    "bdo",
    "blockquote",
    "br",
    "button",
    "canvas",
    "caption",
    "cite",
    "code",
    "col",
    "colgroup",
    "data",
    "datalist",
    "dd",
    "del",
    "details",
    "dfn",
    "dialog",
    "div",
    "dl",
    "dt",
    "em",
    "embed",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "hr",
    "i",
    "iframe",
    "img",
    "input",
    "ins",
    "kbd",
    "label",
    "legend",
    "li",
    "link",
    "main",
    "map",
    "mark",
    "menu",
    "meta",
    "meter",
    "nav",
    "noscript",
    "object",
    "ol",
    "optgroup",
    "option",
    "output",
    "p",
    "picture",
    "pre",
    "progress",
    "q",
    "rp",
    "rt",
    "ruby",
    "s",
    "samp",
    "search",
    "section",
    "select",
    "selectedcontent",
    "slot",
    "small",
    "source",
    "span",
    "strong",
    "style",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "template",
    "textarea",
    "tfoot",
    "th",
    "thead",
    "time",
    "title",
    "tr",
    "track",
    "u",
    "ul",
    "var",
    "video",
    "wbr",
    "math",
    "svg",
    "circle",
    "defs",
    "desc",
    "ellipse",
    "g",
    "image",
    "line",
    "marker",
    "mask",
    "path",
    "pattern",
    "polygon",
    "polyline",
    "rect",
    "stop",
    "symbol",
    "text",
    "tspan",
    "use",
    // SVG names with capitals, written in lower case as a template takes them; the engine
    // restores the capitals when it draws the SVG.
    "clippath",
    "lineargradient",
    "radialgradient",
    "textpath",
    "foreignobject",
    "filter",
    "feblend",
    "fecolormatrix",
    "fecomponenttransfer",
    "fecomposite",
    "feconvolvematrix",
    "fediffuselighting",
    "fedisplacementmap",
    "fedistantlight",
    "fedropshadow",
    "feflood",
    "fefunca",
    "fefuncb",
    "fefuncg",
    "fefuncr",
    "fegaussianblur",
    "feimage",
    "femerge",
    "femergenode",
    "femorphology",
    "feoffset",
    "fepointlight",
    "fespecularlighting",
    "fespotlight",
    "fetile",
    "feturbulence",
];

/// Elements that never have children; they end at their `>`.
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

/// The events `on:name` can name.
const EVENTS: &[&str] = &[
    "click",
    "submit",
    "input",
    "change",
    "dragstart",
    "dragover",
    "drop",
];

pub(super) fn is_void(tag: &str) -> bool {
    VOID.contains(&tag)
}

pub(super) fn resolve_html(
    tag: String,
    span: Span,
    attrs: Vec<Attr>,
    children: Vec<Node>,
) -> syn::Result<Element> {
    check_tag(&tag, span)?;
    check_attrs(&attrs)?;
    match tag.as_str() {
        "style" => check_style_children(&children)?,
        "textarea" | "title" => text_only(&tag, &children)?,
        _ => {}
    }
    let unknown = !tag.contains('-') && !ELEMENTS.contains(&tag.as_str());
    let (key, attrs) = take_key(attrs);
    Ok(Element {
        span,
        kind: Kind::Html { tag, unknown },
        attrs,
        key,
        children,
    })
}

/// `<@{view} .. />` in a document: a `<gpui-view>` slot holding a native GPUI view. Its
/// attributes go on the slot element; it has no children, and its name comes from the view.
pub(super) fn resolve_html_view(
    value: Expr,
    span: Span,
    attrs: Vec<Attr>,
    children: &[Node],
) -> syn::Result<Element> {
    if let Some(child) = children.first() {
        return Err(syn::Error::new(
            child.span(),
            "a native view in a document has no children; write `<@{view} />`",
        ));
    }
    check_attrs(&attrs)?;
    if let Some(name) = attrs.iter().find(|a| a.text == "name") {
        return Err(syn::Error::new(
            name.name.span(),
            "`<@{view}>` names its slot after the view; to name one yourself, write \
             `<gpui-view name=\"..\">` and mount the view with `HtmlDocument::mount`",
        ));
    }
    let (key, attrs) = take_key(attrs);
    Ok(Element {
        span,
        kind: Kind::HtmlView { value },
        attrs,
        key,
        children: Vec::new(),
    })
}

/// Takes `key` out of the attributes: it names a pass of a `for` loop and is not written to
/// the document. Lowering checks that it sits on the element a loop repeats.
fn take_key(attrs: Vec<Attr>) -> (Option<Expr>, Vec<Attr>) {
    let mut key = None;
    let mut rest = Vec::with_capacity(attrs.len());
    for attr in attrs {
        match attr.form {
            AttrForm::Value(value) if attr.text == "key" => key = Some(value),
            form => rest.push(Attr { form, ..attr }),
        }
    }
    (key, rest)
}

fn check_tag(tag: &str, span: Span) -> syn::Result<()> {
    if tag.chars().any(|c| c.is_ascii_uppercase()) {
        return Err(syn::Error::new(
            span,
            format!(
                "write HTML tag names in lower case: `<{}>`",
                tag.to_ascii_lowercase()
            ),
        ));
    }
    match tag {
        "html" | "head" | "body" => Err(syn::Error::new(
            span,
            format!(
                "`<{tag}>` is not written in a document template: the template is the content of \
                 `<body>`. Put `<style>` blocks and elements at the top level"
            ),
        )),
        "script" => Err(syn::Error::new(
            span,
            "documents run no scripts; handle events in Rust with `on:click={..}` and friends",
        )),
        _ => Ok(()),
    }
}

fn check_attrs(attrs: &[Attr]) -> syn::Result<()> {
    for (index, attr) in attrs.iter().enumerate() {
        let span = attr.name.span();
        if attrs
            .get(..index)
            .is_some_and(|before| before.iter().any(|a| a.text == attr.text))
        {
            return Err(syn::Error::new(
                span,
                format!("duplicate `{}` attribute", attr.text),
            ));
        }
        if attr.text == "key" && !matches!(attr.form, AttrForm::Value(_)) {
            return Err(syn::Error::new(
                span,
                "`key` needs a value: write `key={item.id}`",
            ));
        }
        if let Some(event) = attr.text.strip_prefix("on:") {
            if !EVENTS.contains(&event) {
                return Err(syn::Error::new(
                    span,
                    format!(
                        "unknown event `on:{event}`; documents fire {}",
                        EVENTS
                            .iter()
                            .map(|e| format!("`on:{e}`"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                ));
            }
            if matches!(attr.form, AttrForm::Flag | AttrForm::Value(Expr::Lit(_))) {
                return Err(syn::Error::new(
                    span,
                    format!(
                        "`on:{event}` takes a handler: `on:{event}={{|event, window, cx| ..}}`"
                    ),
                ));
            }
        }
        if attr.text == "style"
            && let AttrForm::Value(Expr::Lit(ExprLit {
                lit: Lit::Str(css),
                attrs: _,
            })) = &attr.form
            && let Err(error) = check(&css.value(), CssKind::Declarations)
        {
            return Err(syn::Error::new(
                css.span(),
                error.describe(css, "CSS syntax error"),
            ));
        }
    }
    Ok(())
}

fn check_style_children(children: &[Node]) -> syn::Result<()> {
    for child in children {
        match child {
            Node::Literal(css) => {
                if let Err(error) = check(&css.value(), CssKind::Sheet) {
                    return Err(syn::Error::new(
                        css.span(),
                        error.describe(css, "CSS syntax error"),
                    ));
                }
            }
            Node::Expr(_) => {}
            other => {
                return Err(syn::Error::new(
                    other.span(),
                    "`<style>` holds CSS: a string literal, checked at compile time, or a braced \
                     expression such as `{css!(\"..\")}`",
                ));
            }
        }
    }
    Ok(())
}

fn text_only(tag: &str, children: &[Node]) -> syn::Result<()> {
    children
        .iter()
        .find(|child| !matches!(child, Node::Literal(_) | Node::Expr(_)))
        .map_or(Ok(()), |child| {
            Err(syn::Error::new(
                child.span(),
                format!("`<{tag}>` holds text only: string literals and braced values"),
            ))
        })
}
