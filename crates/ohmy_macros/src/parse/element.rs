//! Tags: opening, closing, self-closing, and the dynamic `<@{expr}>` form. In document mode
//! a tag name may hold hyphens (`my-widget`), and a void element (`<br>`, `<input ..>`) ends at
//! its `>`.

use proc_macro2::Span;
use syn::{Expr, Ident, Token, braced, parse::ParseStream};

use crate::ast::Element;

use super::{
    Mode,
    attr::parse_attrs,
    children::{at_closing_tag, parse_children},
    html_shape::{is_void, resolve_html},
    name::{parse_name, peek_name},
    shape::{RawTag, resolve},
};

pub(super) fn parse_element(input: ParseStream<'_>, mode: Mode) -> syn::Result<Element> {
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

    let tag = parse_tag(input, mode)?;
    let tag_span = tag.span();
    let attrs = parse_attrs(input, tag_span, mode)?;

    let self_closing = input.peek(Token![/]);
    if self_closing {
        input.parse::<Token![/]>()?;
    }
    input.parse::<Token![>]>()?;

    let void = matches!(&tag, RawTag::Html { name, .. } if is_void(name));
    let children = if self_closing || void {
        Vec::new()
    } else {
        let children = parse_children(input, mode)?;
        parse_closing_tag(input, &tag, mode)?;
        children
    };
    match tag {
        RawTag::Html { name, span } => resolve_html(name, span, attrs, children),
        tag => resolve(tag, attrs, children, self_closing),
    }
}

fn parse_tag(input: ParseStream<'_>, mode: Mode) -> syn::Result<RawTag> {
    if mode == Mode::Document {
        if input.peek(Token![@]) {
            return Err(input.error(
                "dynamic tags (`<@{expr}>`) are native `html!` syntax; a document template \
                 takes HTML elements, and a braced child `{..}` takes another template",
            ));
        }
        if peek_name(input) {
            let name = parse_name(input, false)?;
            return Ok(RawTag::Html {
                name: name.text,
                span: name.span,
            });
        }
        return Err(input.error("expected a tag name such as `div`, `p` or `my-widget`"));
    }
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

fn parse_closing_tag(input: ParseStream<'_>, open: &RawTag, mode: Mode) -> syn::Result<()> {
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
    } else if mode == Mode::Document && peek_name(input) {
        let name = parse_name(input, false)?;
        found_span = name.span;
        found = name.text;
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
