//! Attribute parsing: `flag`, `name={expr}`, `name="lit"`, and `name(args)`.

use proc_macro2::Span;
use syn::{
    Expr, Ident, Lit, Token, braced, ext::IdentExt, parenthesized, parse::ParseStream,
    punctuated::Punctuated,
};

use crate::ast::{Attr, AttrForm};

/// Parses attributes up to (not including) `>` or `/>`.
pub(super) fn parse_attrs(input: ParseStream<'_>, tag_span: Span) -> syn::Result<Vec<Attr>> {
    let mut attrs = Vec::new();
    loop {
        if input.is_empty() {
            return Err(syn::Error::new(
                tag_span,
                "this tag is never closed with `>` or `/>`",
            ));
        }
        if input.peek(Token![>]) || input.peek(Token![/]) {
            return Ok(attrs);
        }
        attrs.push(parse_attr(input)?);
    }
}

fn parse_attr(input: ParseStream<'_>) -> syn::Result<Attr> {
    if !input.peek(Ident::peek_any) {
        return Err(input.error(
            "expected an attribute name; names are plain Rust identifiers such as `flex` or `on_click`",
        ));
    }
    let name = Ident::parse_any(input)?;
    reject_css_attribute(&name)?;

    let form = if input.peek(Token![=]) {
        input.parse::<Token![=]>()?;
        AttrForm::Value(parse_value(input, &name)?)
    } else if input.peek(syn::token::Paren) {
        let content;
        parenthesized!(content in input);
        AttrForm::Args(Punctuated::parse_terminated(&content)?)
    } else {
        AttrForm::Flag
    };
    Ok(Attr { name, form })
}

fn parse_value(input: ParseStream<'_>, name: &Ident) -> syn::Result<Expr> {
    if input.peek(syn::token::Brace) {
        let content;
        braced!(content in input);
        let expr: Expr = content.parse()?;
        if !content.is_empty() {
            return Err(content.error("an attribute value takes a single expression"));
        }
        Ok(expr)
    } else if input.peek(Lit) {
        Ok(Expr::Lit(syn::ExprLit {
            attrs: Vec::new(),
            lit: input.parse()?,
        }))
    } else {
        Err(syn::Error::new(
            input.span(),
            format!("expected `{{expr}}` or a literal after `{name}=`"),
        ))
    }
}

fn reject_css_attribute(name: &Ident) -> syn::Result<()> {
    if name == "class" || name == "style" {
        return Err(syn::Error::new(
            name.span(),
            format!(
                "`{name}` is not available in native `html!`: GPUI has no CSS. Style the element \
                 with GPUI methods such as `p_2`, `bg={{..}}` or `text_color={{..}}`; CSS belongs \
                 to document mode"
            ),
        ));
    }
    Ok(())
}
