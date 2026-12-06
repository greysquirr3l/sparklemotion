//! Parser for the `html!` grammar, in native and document mode.
//!
//! Both modes share one grammar: tags, attributes, string and braced children, `if` and
//! `for`. Document mode widens the names (`data-id`, `my-widget`, `on:click`), allows `class`
//! and `style`, ends void elements such as `<br>` at `>`, and takes several top-level nodes.
//!
//! Every user-facing diagnostic is produced here, so the messages live next
//! to the grammar they describe.

mod attr;
mod children;
mod element;
mod html_shape;
mod name;
mod shape;

use syn::parse::ParseStream;

use crate::ast::{Element, Node};

/// Which `html!` is being parsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// `html!`: GPUI elements.
    Native,
    /// `html_document!`: HTML elements for a document.
    Document,
}

/// Parses the whole macro input: exactly one root element.
pub(crate) fn parse_root(input: ParseStream<'_>) -> syn::Result<Element> {
    if input.is_empty() {
        return Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            "`html!` needs one root element, for example `html! { <div /> }`",
        ));
    }
    let root = element::parse_element(input, Mode::Native)?;
    if !input.is_empty() {
        return Err(input.error(
            "`html!` takes exactly one root element; wrap sibling elements in a single `<div>`",
        ));
    }
    Ok(root)
}

/// Parses a document template: any number of nodes, the content of `<body>`.
pub(crate) fn parse_document(input: ParseStream<'_>) -> syn::Result<Vec<Node>> {
    let nodes = children::parse_children(input, Mode::Document)?;
    if !input.is_empty() {
        return Err(input.error("closing tag without a matching opening tag"));
    }
    Ok(nodes)
}
