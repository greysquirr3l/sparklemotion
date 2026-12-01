//! Procedural macros for `ohmy`.
//!
//! This crate only parses and lowers the `html!` input; it has no GPUI
//! dependency, so macro expansion never pulls in a renderer. Use the macro
//! through the `ohmy` crate, which re-exports it with the runtime support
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
mod lower;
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
/// Documentation and runnable examples live on the re-export in the `ohmy`
/// crate, because the expansion refers to `ohmy` paths.
#[proc_macro]
pub fn html(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    expand(input.into()).into()
}

/// Expands macro input to tokens, or to a `compile_error!` on a bad input.
fn expand(input: TokenStream) -> TokenStream {
    match syn::parse::Parser::parse2(parse::parse_root, input) {
        Ok(root) => lower::lower_root(&root),
        Err(error) => error.into_compile_error(),
    }
}
