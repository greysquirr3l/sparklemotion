//! Parser for the `html!` grammar.
//!
//! Every user-facing diagnostic is produced here, so the messages live next
//! to the grammar they describe.

mod attr;
mod children;
mod element;
mod shape;

use syn::parse::ParseStream;

use crate::ast::Element;

/// Parses the whole macro input: exactly one root element.
pub(crate) fn parse_root(input: ParseStream<'_>) -> syn::Result<Element> {
    if input.is_empty() {
        return Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            "`html!` needs one root element, for example `html! { <div /> }`",
        ));
    }
    let root = element::parse_element(input)?;
    if !input.is_empty() {
        return Err(input.error(
            "`html!` takes exactly one root element; wrap sibling elements in a single `<div>`",
        ));
    }
    Ok(root)
}
