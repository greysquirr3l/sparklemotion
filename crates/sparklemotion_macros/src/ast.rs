//! Syntax tree produced by the parser and consumed by lowering.
//!
//! The parser has already checked the structural rules (leaf tags, `img`
//! source, text content, duplicate `id`/`key`), so every value of these types
//! is lowerable.

use proc_macro2::Span;
use syn::{Expr, Ident, Pat, punctuated::Punctuated, token::Comma};

/// One `html!` element together with its resolved shape.
pub(crate) struct Element {
    /// Span of the tag name (or the `@` of a dynamic tag). Scope locations derive from it.
    pub(crate) span: Span,
    pub(crate) kind: Kind,
    pub(crate) attrs: Vec<Attr>,
    /// Value of `key={..}`, already removed from `attrs`.
    pub(crate) key: Option<Expr>,
    pub(crate) children: Vec<Node>,
}

pub(crate) enum Kind {
    Div,
    Svg,
    /// `source` is lifted out of the attribute list because it is the constructor argument.
    Img {
        source: Expr,
    },
    /// `content` is the single literal or braced expression. `id` is the optional `id` attribute.
    Text {
        content: Expr,
        id: Option<Expr>,
    },
    /// `<@{expr}>`: an existing GPUI value that receives attributes and children.
    Dynamic {
        value: Expr,
    },
    /// An HTML element of a document template. `unknown` is set for a name that is not an
    /// HTML element and has no hyphen, which the expansion warns about.
    Html {
        tag: String,
        unknown: bool,
    },
    /// `<@{view} />` in a document template: a `<gpui-view>` slot holding the native view.
    HtmlView {
        value: Expr,
    },
}

/// A method call written as an attribute.
pub(crate) struct Attr {
    /// The name, or its first part in document mode (`data` of `data-id`), for spans and for
    /// the method call of native mode.
    pub(crate) name: Ident,
    /// The whole name as written: `data-id`, `on:click`. The identifier's text in native mode.
    pub(crate) text: String,
    pub(crate) form: AttrForm,
}

pub(crate) enum AttrForm {
    /// `flex` becomes `.flex()`.
    Flag,
    /// `w={x}` or `w="x"` becomes `.w(x)`.
    Value(Expr),
    /// `w(a, b)` becomes `.w(a, b)`.
    Args(Punctuated<Expr, Comma>),
}

pub(crate) enum Node {
    Element(Box<Element>),
    /// A bare string literal child.
    Literal(syn::LitStr),
    /// A braced expression child.
    Expr(Expr),
    If(IfNode),
    For(ForNode),
}

/// `{if cond { .. } else { .. }}` or `{if let pat = e { .. } else { .. }}`.
pub(crate) struct IfNode {
    pub(crate) span: Span,
    pub(crate) condition: Expr,
    pub(crate) then_branch: Vec<Node>,
    pub(crate) else_branch: ElseBranch,
}

pub(crate) enum ElseBranch {
    Block(Vec<Node>),
    If(Box<IfNode>),
}

/// `{for pat in iter { .. }}`.
pub(crate) struct ForNode {
    pub(crate) span: Span,
    pub(crate) pat: Pat,
    pub(crate) iter: Expr,
    pub(crate) body: Vec<Node>,
}

impl Node {
    /// Span used when a diagnostic points at this child.
    pub(crate) fn span(&self) -> Span {
        match self {
            Self::Element(element) => element.span,
            Self::Literal(lit) => lit.span(),
            Self::Expr(expr) => syn::spanned::Spanned::span(expr),
            Self::If(node) => node.span,
            Self::For(node) => node.span,
        }
    }
}
