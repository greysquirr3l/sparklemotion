//! Procedural macros for `sparklemotion`.
//!
//! This crate only parses and lowers the `html!` input; it has no GPUI
//! dependency, so macro expansion never pulls in a renderer. Use the macro
//! through the `sparklemotion` crate, which re-exports it with the runtime support
//! the generated code calls.

#![cfg_attr(
    test,
    expect(
        dead_code_pub_in_binary,
        reason = "the test harness builds this crate as a binary and never calls the macro entry point"
    )
)]

// unreachable_pub forbids plain `pub` here, so redundant_pub_crate cannot be satisfied.
#[expect(
    clippy::redundant_pub_crate,
    reason = "conflicts with unreachable_pub in a proc-macro crate"
)]
mod ast;
#[expect(
    clippy::redundant_pub_crate,
    reason = "conflicts with unreachable_pub in a proc-macro crate"
)]
mod css_check;
// Generated from the engine's property table; see the file's header.
#[expect(
    clippy::redundant_pub_crate,
    reason = "conflicts with unreachable_pub in a proc-macro crate"
)]
mod css_properties;
#[expect(
    clippy::redundant_pub_crate,
    reason = "conflicts with unreachable_pub in a proc-macro crate"
)]
mod lower;
#[expect(
    clippy::redundant_pub_crate,
    reason = "conflicts with unreachable_pub in a proc-macro crate"
)]
mod lower_document;
#[expect(
    clippy::redundant_pub_crate,
    reason = "conflicts with unreachable_pub in a proc-macro crate"
)]
mod parse;

#[cfg(test)]
mod tests;

use proc_macro2::TokenStream;

/// Builds a GPUI element tree from HTML-like syntax.
///
/// Documentation and runnable examples live on the re-export in the `sparklemotion`
/// crate, because the expansion refers to `sparklemotion` paths.
#[proc_macro]
pub fn html(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    expand(input.into()).into()
}

/// Builds a document template from standard HTML and CSS.
///
/// Documentation and runnable examples live on the re-export in the `sparklemotion`
/// crate, because the expansion refers to `sparklemotion` paths.
#[proc_macro]
pub fn html_document(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    expand_document(input.into()).into()
}

/// Checks a CSS string literal at compile time and expands to it.
///
/// Documentation and runnable examples live on the re-export in the `sparklemotion`
/// crate.
#[proc_macro]
pub fn css(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    expand_css(input.into()).into()
}

/// Expands macro input to tokens, or to a `compile_error!` on a bad input.
fn expand(input: TokenStream) -> TokenStream {
    match syn::parse::Parser::parse2(parse::parse_root, input) {
        Ok(root) => lower::lower_root(&root),
        Err(error) => error.into_compile_error(),
    }
}

/// Expands `html_document!` input.
fn expand_document(input: TokenStream) -> TokenStream {
    match syn::parse::Parser::parse2(parse::parse_document, input) {
        Ok(nodes) => lower_document::lower_document(&nodes),
        Err(error) => error.into_compile_error(),
    }
}

/// Expands `css!` input: one string literal, returned as it is when its CSS parses.
fn expand_css(input: TokenStream) -> TokenStream {
    let css = match syn::parse2::<syn::LitStr>(input) {
        Ok(css) => css,
        Err(error) => {
            return syn::Error::new(
                error.span(),
                "`css!` takes one string literal, such as `css!(\"p { color: teal }\")`",
            )
            .into_compile_error();
        }
    };
    if let Err(error) = css_check::check(&css.value(), css_check::CssKind::Sheet) {
        return syn::Error::new(css.span(), error.describe(&css, "CSS syntax error"))
            .into_compile_error();
    }
    let warnings = lower_document::css_warnings(&css, css_check::CssKind::Sheet);
    if warnings.is_empty() {
        quote::quote!(#css)
    } else {
        // A block, so the warnings can sit beside the literal in a `const` initializer.
        quote::quote!({ #warnings #css })
    }
}
