//! Lowering for document mode: the syntax tree becomes code that builds a
//! `DocumentTemplate`, the data the document view mounts and patches.
//!
//! Literal text and attribute values stay `&'static str`; braced values are converted when the
//! template is evaluated. `if` and `for` become fragments, so a branch that changes is replaced
//! as a unit.

use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::{Expr, ExprLit, Lit};

use crate::ast::{Attr, AttrForm, Element, ElseBranch, ForNode, IfNode, Kind, Node};

/// The domain module the template types live in.
fn t() -> TokenStream {
    quote!(::ohmy::domain::template)
}

fn cow() -> TokenStream {
    quote!(::std::borrow::Cow)
}

/// A name the caller's code cannot see or shadow.
fn hidden(name: &str) -> Ident {
    format_ident!("{}", name, span = Span::mixed_site())
}

/// Lowers the template's top-level nodes.
pub(crate) fn lower_document(nodes: &[Node]) -> TokenStream {
    let all = hidden("nodes");
    let filled = filled(&all, nodes);
    quote! {
        {
            #filled
            ::ohmy::adapters::primary::document::DocumentTemplate::new(#all)
        }
    }
}

/// `let target = Vec::new();` followed by the code that pushes `nodes` into it. The binding
/// is `mut` and the pushing block written only when there are nodes, so the expansion raises
/// no unused warnings in the caller's crate.
fn filled(target: &Ident, nodes: &[Node]) -> TokenStream {
    if nodes.is_empty() {
        return quote!(let #target = ::std::vec::Vec::new(););
    }
    let out = hidden("out");
    let children = lower_nodes(nodes, &out);
    quote! {
        let mut #target = ::std::vec::Vec::new();
        {
            let #out = &mut #target;
            #children
        }
    }
}

fn lower_nodes(nodes: &[Node], out: &Ident) -> TokenStream {
    nodes.iter().map(|node| lower_node(node, out)).collect()
}

fn lower_node(node: &Node, out: &Ident) -> TokenStream {
    let t = t();
    let cow = cow();
    match node {
        Node::Element(element) => lower_element(element, out),
        Node::Literal(lit) => quote_spanned! {lit.span()=>
            #out.push(#t::TemplateNode::Text(#cow::Borrowed(#lit)));
        },
        Node::Expr(expr) => quote! {
            #t::TemplateChild::push_into(#expr, #out);
        },
        Node::If(node) => lower_if_node(node, out),
        Node::For(node) => lower_for(node, out),
    }
}

fn lower_element(element: &Element, out: &Ident) -> TokenStream {
    let t = t();
    let Kind::Html { tag, unknown } = &element.kind else {
        return quote_spanned! {element.span=>
            ::core::compile_error!("a native `html!` element in a document template");
        };
    };
    let el = hidden("element");
    let warning = if *unknown {
        unknown_tag_warning(tag, element.span)
    } else {
        TokenStream::new()
    };
    let attrs: Vec<TokenStream> = element
        .attrs
        .iter()
        .map(|attr| lower_attr(attr, &el))
        .collect();
    let children = if element.children.is_empty() {
        TokenStream::new()
    } else {
        let children = lower_nodes(&element.children, out);
        quote! {
            {
                let #out = &mut #el.children;
                #children
            }
        }
    };
    let binding = if attrs.is_empty() && element.children.is_empty() {
        quote!(let #el = #t::TemplateElement::new(#tag);)
    } else {
        quote!(let mut #el = #t::TemplateElement::new(#tag);)
    };
    let span = element.span;
    quote_spanned! {span=>
        {
            #warning
            #binding
            #(#attrs)*
            #children
            #out.push(#t::TemplateNode::Element(#el));
        }
    }
}

/// A deprecation warning at the tag: the only warning a macro can raise on stable Rust.
fn unknown_tag_warning(tag: &str, span: Span) -> TokenStream {
    let note = format!(
        "`<{tag}>` is not an HTML element; custom elements need a hyphen, such as `<my-{tag}>`"
    );
    quote_spanned! {span=>
        #[deprecated(note = #note)]
        const UNKNOWN_HTML_TAG: () = ();
        let () = UNKNOWN_HTML_TAG;
    }
}

fn lower_attr(attr: &Attr, el: &Ident) -> TokenStream {
    let t = t();
    let cow = cow();
    let name = &attr.text;
    let span = attr.name.span();
    if let Some(event) = name.strip_prefix("on:") {
        let variant = format_ident!("{}", listen_variant(event), span = span);
        let AttrForm::Value(handler) = &attr.form else {
            return TokenStream::new();
        };
        return quote_spanned! {span=>
            #el.listeners.push((
                #t::Listen::#variant,
                ::ohmy::adapters::primary::document::event_handler(#handler),
            ));
        };
    }
    match &attr.form {
        AttrForm::Flag => quote_spanned! {span=>
            #el.attributes.push((#cow::Borrowed(#name), #cow::Borrowed("")));
        },
        AttrForm::Value(Expr::Lit(ExprLit {
            lit: Lit::Str(value),
            ..
        })) => quote_spanned! {span=>
            #el.attributes.push((#cow::Borrowed(#name), #cow::Borrowed(#value)));
        },
        AttrForm::Value(value) => {
            let bound = hidden("value");
            quote_spanned! {span=>
                if let ::core::option::Option::Some(#bound) =
                    #t::AttributeValue::into_attribute(#value)
                {
                    #el.attributes.push((#cow::Borrowed(#name), #bound));
                }
            }
        }
        // The parser refuses the call form in document mode.
        AttrForm::Args(_) => TokenStream::new(),
    }
}

fn listen_variant(event: &str) -> &'static str {
    match event {
        "submit" => "Submit",
        "input" => "Input",
        "change" => "Change",
        "dragstart" => "DragStart",
        "dragover" => "DragOver",
        "drop" => "Drop",
        _ => "Click",
    }
}

/// `{if ..}`: the branch taken fills a fragment tagged with the branch's number.
fn lower_if_node(node: &IfNode, out: &Ident) -> TokenStream {
    let t = t();
    let branch = hidden("branch");
    let tag = hidden("tag");
    let chain = lower_if_chain(node, &branch, 0);
    quote! {
        {
            let (#tag, #branch): (u32, ::std::vec::Vec<_>) = #chain;
            #out.push(#t::TemplateNode::Fragment(#t::Fragment {
                tag: #tag,
                children: #branch,
            }));
        }
    }
}

/// Each arm evaluates to its branch number and its nodes.
fn lower_if_chain(node: &IfNode, branch: &Ident, index: u32) -> TokenStream {
    let condition = &node.condition;
    let arm = |nodes: &[Node], index: u32| {
        let filled = filled(branch, nodes);
        quote!({ #filled (#index, #branch) })
    };
    let then_branch = arm(&node.then_branch, index);
    let next = index.saturating_add(1);
    let else_branch = match &node.else_branch {
        ElseBranch::Block(children) => arm(children, next),
        ElseBranch::If(nested) => lower_if_chain(nested, branch, next),
    };
    quote! {
        if #condition #then_branch else #else_branch
    }
}

/// `{for ..}`: one fragment for the loop, holding one fragment per pass.
fn lower_for(node: &ForNode, out: &Ident) -> TokenStream {
    let t = t();
    let ForNode { pat, iter, .. } = node;
    let items = hidden("items");
    let item = hidden("item");
    let body = filled(&item, &node.body);
    quote! {
        {
            let mut #items = ::std::vec::Vec::new();
            for #pat in #iter {
                #body
                #items.push(#t::TemplateNode::Fragment(#t::Fragment { tag: 0, children: #item }));
            }
            #out.push(#t::TemplateNode::Fragment(#t::Fragment { tag: 0, children: #items }));
        }
    }
}
