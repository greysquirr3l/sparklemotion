//! Child lists: string literals, braced expressions, elements, `if` and `for`.

use syn::{Expr, Pat, Token, braced, parse::ParseStream};

use crate::ast::{ElseBranch, ForNode, IfNode, Node};

use super::element::parse_element;

/// Parses children until the stream ends or a closing tag (`</`) starts.
pub(super) fn parse_children(input: ParseStream<'_>) -> syn::Result<Vec<Node>> {
    let mut children = Vec::new();
    while !input.is_empty() && !at_closing_tag(input) {
        children.push(parse_child(input)?);
    }
    Ok(children)
}

pub(super) fn at_closing_tag(input: ParseStream<'_>) -> bool {
    input.peek(Token![<]) && input.peek2(Token![/])
}

fn parse_child(input: ParseStream<'_>) -> syn::Result<Node> {
    if input.peek(syn::LitStr) {
        Ok(Node::Literal(input.parse()?))
    } else if input.peek(syn::Lit) {
        Err(input.error("only string literals can be bare children; wrap other values in `{..}`"))
    } else if input.peek(Token![<]) {
        Ok(Node::Element(Box::new(parse_element(input)?)))
    } else if input.peek(syn::token::Brace) {
        parse_braced(input)
    } else {
        Err(input.error("expected a child: an element, a string literal, or a braced `{..}`"))
    }
}

fn parse_braced(input: ParseStream<'_>) -> syn::Result<Node> {
    let content;
    braced!(content in input);
    let node = if content.peek(Token![if]) {
        Node::If(parse_if(&content)?)
    } else if content.peek(Token![for]) {
        Node::For(parse_for(&content)?)
    } else {
        Node::Expr(content.parse()?)
    };
    if !content.is_empty() {
        return Err(content.error("a braced child takes a single expression, `if`, or `for`"));
    }
    Ok(node)
}

fn parse_if(input: ParseStream<'_>) -> syn::Result<IfNode> {
    let keyword: Token![if] = input.parse()?;
    let condition = Expr::parse_without_eager_brace(input)?;
    let then_branch = parse_branch(input)?;
    if !input.peek(Token![else]) {
        return Err(syn::Error::new(
            keyword.span,
            "`if` in `html!` children needs an `else` branch; use `else {}` for no children",
        ));
    }
    input.parse::<Token![else]>()?;
    let else_branch = if input.peek(Token![if]) {
        ElseBranch::If(Box::new(parse_if(input)?))
    } else {
        ElseBranch::Block(parse_branch(input)?)
    };
    Ok(IfNode {
        span: keyword.span,
        condition,
        then_branch,
        else_branch,
    })
}

fn parse_for(input: ParseStream<'_>) -> syn::Result<ForNode> {
    let keyword: Token![for] = input.parse()?;
    let pat = Pat::parse_multi_with_leading_vert(input)?;
    input.parse::<Token![in]>()?;
    let iter = Expr::parse_without_eager_brace(input)?;
    let body = parse_branch(input)?;
    Ok(ForNode {
        span: keyword.span,
        pat,
        iter,
        body,
    })
}

/// Parses a `{ children }` block.
fn parse_branch(input: ParseStream<'_>) -> syn::Result<Vec<Node>> {
    let content;
    braced!(content in input);
    let children = parse_children(&content)?;
    if !content.is_empty() {
        return Err(content.error("unexpected closing tag inside a branch"));
    }
    Ok(children)
}
