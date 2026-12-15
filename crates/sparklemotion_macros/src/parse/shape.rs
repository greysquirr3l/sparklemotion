//! Structural rules that depend on the tag: leaf tags, `img` source, `text`
//! content, and unique `id`/`key` attributes.

use proc_macro2::Span;
use syn::{Expr, Ident};

use crate::ast::{Attr, AttrForm, Element, Kind, Node};

/// A tag as written, before the shape rules run.
pub(super) enum RawTag {
    Named(Ident),
    Dynamic {
        value: Expr,
        span: Span,
    },
    /// A document-mode tag; the name may hold hyphens.
    Html {
        name: String,
        span: Span,
    },
}

impl RawTag {
    pub(super) fn span(&self) -> Span {
        match self {
            Self::Named(ident) => ident.span(),
            Self::Dynamic { span, value: _ } | Self::Html { span, name: _ } => *span,
        }
    }

    /// The text that must follow `</` to close this tag.
    pub(super) fn display_name(&self) -> String {
        match self {
            Self::Named(ident) => ident.to_string(),
            Self::Dynamic { value: _, span: _ } => "@".to_owned(),
            Self::Html { name, span: _ } => name.clone(),
        }
    }
}

pub(super) fn resolve(
    tag: RawTag,
    attrs: Vec<Attr>,
    children: Vec<Node>,
    self_closing: bool,
) -> syn::Result<Element> {
    let span = tag.span();
    let (attrs, key) = take_unique(attrs, "key")?;
    ensure_unique(&attrs, "id")?;

    let (kind, attrs) = match tag {
        RawTag::Dynamic { value, span: _ } => (Kind::Dynamic { value }, attrs),
        // `parse_element` resolves document tags itself; this keeps the match whole.
        RawTag::Html { name, span } => {
            return super::html_shape::resolve_html(name, span, attrs, children);
        }
        RawTag::Named(name) => match name.to_string().as_str() {
            "div" => (Kind::Div, attrs),
            "svg" => {
                reject_children(&name, &children)?;
                (Kind::Svg, attrs)
            }
            "img" => {
                reject_children(&name, &children)?;
                let (attrs, source) = take_unique(attrs, "source")?;
                let source = source.ok_or_else(|| {
                    syn::Error::new(span, "`<img>` needs a `source={..}` attribute")
                })?;
                (Kind::Img { source }, attrs)
            }
            "text" => {
                let content = text_content(span, self_closing, children.as_slice())?;
                let (attrs, id) = take_unique(attrs, "id")?;
                return Ok(Element {
                    span,
                    kind: Kind::Text { content, id },
                    attrs,
                    key,
                    children: Vec::new(),
                });
            }
            other => {
                return Err(syn::Error::new(
                    span,
                    format!(
                        "unknown tag `<{other}>`; the intrinsic tags are `div`, `svg`, `img` and \
                         `text`. To use an existing GPUI value, write `<@{{expr}}>`"
                    ),
                ));
            }
        },
    };
    Ok(Element {
        span,
        kind,
        attrs,
        key,
        children,
    })
}

fn reject_children(tag: &Ident, children: &[Node]) -> syn::Result<()> {
    children.first().map_or(Ok(()), |child| {
        Err(syn::Error::new(
            child.span(),
            format!("`<{tag}>` is a leaf element and cannot have children"),
        ))
    })
}

fn text_content(span: Span, self_closing: bool, children: &[Node]) -> syn::Result<Expr> {
    let message = "`<text>` takes exactly one string literal or braced expression";
    if self_closing {
        return Err(syn::Error::new(span, message));
    }
    match children {
        [Node::Literal(lit)] => Ok(Expr::Lit(syn::ExprLit {
            attrs: Vec::new(),
            lit: syn::Lit::Str(lit.clone()),
        })),
        [Node::Expr(expr)] => Ok(expr.clone()),
        [] => Err(syn::Error::new(span, message)),
        [first, ..] => Err(syn::Error::new(first.span(), message)),
    }
}

/// Removes the attribute called `name`, which may appear at most once, and
/// returns its value. Only the `name={..}` and `name="lit"` forms carry a value.
fn take_unique(attrs: Vec<Attr>, name: &str) -> syn::Result<(Vec<Attr>, Option<Expr>)> {
    ensure_unique(&attrs, name)?;
    let mut rest = Vec::with_capacity(attrs.len());
    let mut value = None;
    for attr in attrs {
        if attr.name != name {
            rest.push(attr);
            continue;
        }
        match attr.form {
            AttrForm::Value(expr) => value = Some(expr),
            AttrForm::Flag | AttrForm::Args(_) => {
                return Err(syn::Error::new(
                    attr.name.span(),
                    format!("`{name}` needs a value: write `{name}={{..}}`"),
                ));
            }
        }
    }
    Ok((rest, value))
}

fn ensure_unique(attrs: &[Attr], name: &str) -> syn::Result<()> {
    let mut seen = attrs.iter().filter(|attr| attr.name == name);
    seen.next();
    seen.next().map_or(Ok(()), |duplicate| {
        Err(syn::Error::new(
            duplicate.name.span(),
            format!("duplicate `{name}` attribute"),
        ))
    })
}
