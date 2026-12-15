//! Names in document mode: `data-user-id`, `my-widget`, `on:click`. Rust splits them into
//! identifiers and punctuation, so they are joined back here.

use proc_macro2::Span;
use syn::{Ident, LitInt, Token, ext::IdentExt, parse::ParseStream};

/// A name as written, with the span of its first part.
pub(super) struct Name {
    pub(super) text: String,
    pub(super) span: Span,
    pub(super) first: Ident,
}

/// True when a name starts here.
pub(super) fn peek_name(input: ParseStream<'_>) -> bool {
    input.peek(Ident::peek_any)
}

/// Parses `part(-part)*`, and one `:part` after it when `colon` is set. A part is an
/// identifier or keyword, or digits after a `-` (`aria-level-2`).
pub(super) fn parse_name(input: ParseStream<'_>, colon: bool) -> syn::Result<Name> {
    let first = Ident::parse_any(input)?;
    let span = first.span();
    let mut text = first.to_string();
    let mut seen_colon = false;
    loop {
        if input.peek(Token![-]) && !input.peek(Token![-=]) {
            let fork = input.fork();
            fork.parse::<Token![-]>()?;
            if !(fork.peek(Ident::peek_any) || fork.peek(LitInt)) {
                break;
            }
            input.parse::<Token![-]>()?;
            text.push('-');
            if input.peek(LitInt) {
                text.push_str(&input.parse::<LitInt>()?.to_string());
            } else {
                text.push_str(&Ident::parse_any(input)?.to_string());
            }
        } else if colon && !seen_colon && input.peek(Token![:]) && !input.peek(Token![::]) {
            input.parse::<Token![:]>()?;
            seen_colon = true;
            text.push(':');
            text.push_str(&Ident::parse_any(input)?.to_string());
        } else {
            break;
        }
    }
    Ok(Name { text, span, first })
}
