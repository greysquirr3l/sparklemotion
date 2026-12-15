//! Lowering from the syntax tree to GPUI's fluent builder calls.
//!
//! No method registry exists: attributes become method calls in source order
//! and rustc decides whether each call is valid.

use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};

use crate::ast::{Attr, AttrForm, Element, ElseBranch, ForNode, IfNode, Kind, Node};

/// Lowers the root element. The root keeps its concrete GPUI type.
pub(crate) fn lower_root(root: &Element) -> TokenStream {
    let element = lower_element(root);
    // The proposal's expansion opens with the GPUI prelude. Nested blocks
    // inherit it, so only the root block carries the `use`.
    quote! {
        {
            use ::sparklemotion::__gpui::prelude::*;
            #element
        }
    }
}

fn lower_element(element: &Element) -> TokenStream {
    let built = build(element);
    let span = element.span;
    match (
        &element.key,
        matches!(element.kind, Kind::Dynamic { value: _ }),
    ) {
        (Some(key), _) => quote_spanned! {span=>
            ::sparklemotion::adapters::primary::html::keyed(#key, #built)
        },
        (None, true) => quote_spanned! {span=>
            ::sparklemotion::adapters::primary::html::scoped(#built)
        },
        (None, false) => built,
    }
}

fn build(element: &Element) -> TokenStream {
    if let Kind::Dynamic { value } = &element.kind
        && element.attrs.is_empty()
        && element.children.is_empty()
    {
        return quote!(#value);
    }
    let attrs = element.attrs.iter().map(lower_attr);
    let el = el_ident();
    let gpui = quote!(::sparklemotion::__gpui);

    let (setup, base) = match &element.kind {
        Kind::Div => (TokenStream::new(), quote!(#gpui::div())),
        Kind::Svg => (TokenStream::new(), quote!(#gpui::svg())),
        Kind::Img { source } => (TokenStream::new(), quote!(#gpui::img(#source))),
        Kind::Text { content, id } => (
            TokenStream::new(),
            text_macro(element.span, id.as_ref(), content),
        ),
        // Bound first so an operator expression binds correctly to the method chain.
        Kind::Dynamic { value } => (quote!(let #el = #value;), quote!(#el)),
        // Only the document-mode parser makes HTML elements.
        Kind::Html { tag: _, unknown: _ } => (
            TokenStream::new(),
            quote_spanned!(element.span=> ::core::compile_error!("an HTML element in native `html!`")),
        ),
        Kind::HtmlView { value: _ } => (
            TokenStream::new(),
            quote_spanned!(element.span=> ::core::compile_error!(
                "a native view in a document template; write it in document mode"
            )),
        ),
    };

    if element.children.is_empty() {
        return if setup.is_empty() {
            quote!(#base #(#attrs)*)
        } else {
            quote!({ #setup #base #(#attrs)* })
        };
    }
    let children = lower_children(&element.children, &el);
    quote! {
        {
            #setup
            let mut #el = #base #(#attrs)*;
            #children
            #el
        }
    }
}

fn text_macro(span: Span, id: Option<&syn::Expr>, content: &syn::Expr) -> TokenStream {
    id.map_or_else(
        || quote_spanned!(span=> ::sparklemotion::__gpui::text!(#content)),
        |id| quote_spanned!(span=> ::sparklemotion::__gpui::text!(id = #id, #content)),
    )
}

fn lower_attr(attr: &Attr) -> TokenStream {
    let name = &attr.name;
    let span = name.span();
    match &attr.form {
        AttrForm::Flag => quote_spanned!(span=> .#name()),
        AttrForm::Value(value) => quote_spanned!(span=> .#name(#value)),
        AttrForm::Args(args) => quote_spanned!(span=> .#name(#args)),
    }
}

fn lower_children(children: &[Node], el: &Ident) -> TokenStream {
    children
        .iter()
        .map(|child| lower_child(child, el))
        .collect()
}

fn lower_child(child: &Node, el: &Ident) -> TokenStream {
    match child {
        Node::Element(element) => push(el, &lower_element(element)),
        Node::Literal(lit) => {
            let text = quote_spanned!(lit.span()=> ::sparklemotion::__gpui::text!(#lit));
            push(el, &text)
        }
        Node::Expr(expr) => push(el, &quote!(#expr)),
        Node::If(node) => lower_if(node, el),
        Node::For(node) => lower_for(node, el),
    }
}

fn push(el: &Ident, child: &TokenStream) -> TokenStream {
    quote! {
        ::sparklemotion::__gpui::ParentElement::extend(
            &mut #el,
            ::core::iter::once(::sparklemotion::__gpui::IntoElement::into_any_element(#child)),
        );
    }
}

fn lower_if(node: &IfNode, el: &Ident) -> TokenStream {
    let condition = &node.condition;
    let then_branch = lower_children(&node.then_branch, el);
    let else_branch = match &node.else_branch {
        ElseBranch::Block(children) => {
            let children = lower_children(children, el);
            quote!({ #children })
        }
        ElseBranch::If(nested) => lower_if(nested, el),
    };
    quote! {
        if #condition { #then_branch } else #else_branch
    }
}

fn lower_for(node: &ForNode, el: &Ident) -> TokenStream {
    let ForNode {
        pat,
        iter,
        span: _,
        body: _,
    } = node;
    let body = lower_children(&node.body, el);
    quote! {
        for #pat in #iter { #body }
    }
}

/// Hygienic name for the element under construction.
fn el_ident() -> Ident {
    format_ident!("element", span = Span::mixed_site())
}
