//! Compile-fail tests: every proposal diagnostic, with the stderr pinned.
//! Regenerate with `TRYBUILD=overwrite` on the pinned toolchain; rustc
//! wording differs between versions.

#[test]
fn html_diagnostics() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/ui/*.rs");
}
