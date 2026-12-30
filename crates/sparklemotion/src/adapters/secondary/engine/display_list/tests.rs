//! Display list builder tests. They run against the real blitz-dom.
#![expect(
    clippy::literal_string_with_formatting_args,
    reason = "inline CSS such as `a{height:1px}` looks like a format argument"
)]

mod controls;
mod fonts;
#[cfg(feature = "serde")]
mod golden;
mod images;
mod items;
mod order;
mod payload;
mod png;
mod props;
mod scroll_range;
mod smoke;
mod support;
mod unsupported;
