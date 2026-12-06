//! Compile-time checks of `html_document!` and `css!`: malformed CSS and unknown tags fail,
//! and a realistic template compiles without a single warning. Regenerate the `.stderr` files
//! with `TRYBUILD=overwrite` on the pinned toolchain.

#![cfg(feature = "document")]

#[test]
fn html_document_diagnostics() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/ui_document/fail_*.rs");
    cases.pass("tests/ui_document/pass_*.rs");
}
