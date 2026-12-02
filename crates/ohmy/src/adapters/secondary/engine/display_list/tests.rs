//! Display list builder tests. They run against the real blitz-dom.
#![expect(
    clippy::literal_string_with_formatting_args,
    reason = "inline CSS such as `a{height:1px}` looks like a format argument"
)]

mod fonts;
#[cfg(feature = "serde")]
mod golden;
mod images;
mod items;
mod order;
mod payload;
mod png;
mod props;
mod smoke;
mod support;
mod test_font;
mod unsupported;
