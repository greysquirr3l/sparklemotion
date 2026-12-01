//! Tags: opening, closing, self-closing, and the dynamic `<@{expr}>` form.

use proc_macro2::Span;
use syn::{Expr, Ident, Token, braced, parse::ParseStream};

use crate::ast::Element;

use super::{
    attr::parse_attrs,
    children::{at_closing_tag, parse_children},
    shape::{RawTag, resolve},
};

pub(super) fn parse_element(input: ParseStream<'_>) -> syn::Result<Element> {
    let open: Token![<] = input.parse()?;
    if input.peek(Token![>]) {
        return Err(syn::Error::new(
            open.span,
            "fragments (`<>..</>`) are not supported; wrap the children in a `<div>`",
        ));
    }
    if input.peek(Token![/]) {
        return Err(syn::Error::new(
            open.span,
            "closing tag without a matching opening tag",
        ));
    }

    let tag = parse_tag(input)?;
    let tag_span = tag.span();
    let attrs = parse_attrs(input, tag_span)?;

    let self_closing = input.peek(Token![/]);
    if self_closing {
        input.parse::<Token![/]>()?;
    }
    input.parse::<Token![>]>()?;

    let children = if self_closing {
        Vec::new()
    } else {
        let children = parse_children(input)?;
        parse_closing_tag(input, &tag)?;
        children
    };
    resolve(tag, attrs, children, self_closing)
}

fn parse_tag(input: ParseStream<'_>) -> syn::Result<RawTag> {
    if input.peek(Token![@]) {
        let at: Token![@] = input.parse()?;
        if !input.peek(syn::token::Brace) {
            return Err(input.error("a dynamic tag is written `<@{expr}>`"));
        }
        let content;
        braced!(content in input);
        let value: Expr = content.parse()?;
        if !content.is_empty() {
            return Err(content.error("a dynamic tag takes a single expression"));
        }
        return Ok(RawTag::Dynamic {
            value,
            span: at.span,
        });
    }
    if input.peek(Ident) {
        return Ok(RawTag::Named(input.parse()?));
    }
    Err(input.error("expected a tag name (`div`, `svg`, `img`, `text`) or `@{expr}`"))
}

fn parse_closing_tag(input: ParseStream<'_>, open: &RawTag) -> syn::Result<()> {
    if input.is_empty() || !at_closing_tag(input) {
        return Err(syn::Error::new(
            open.span(),
            format!("unclosed tag; expected `</{}>`", open.display_name()),
        ));
    }
    input.parse::<Token![<]>()?;
    input.parse::<Token![/]>()?;
    let found_span: Span;
    let found: String;
    if input.peek(Token![@]) {
        found_span = input.parse::<Token![@]>()?.span;
        found = "@".to_owned();
    } else if input.peek(Ident) {
        let ident: Ident = input.parse()?;
        found_span = ident.span();
        found = ident.to_string();
    } else {
        return Err(input.error("expected the name of the tag being closed"));
    }
    if found != open.display_name() {
        return Err(syn::Error::new(
            found_span,
            format!(
                "mismatched closing tag: expected `</{}>`, found `</{found}>`",
                open.display_name()
            ),
        ));
    }
    input.parse::<Token![>]>()?;
    Ok(())
}
