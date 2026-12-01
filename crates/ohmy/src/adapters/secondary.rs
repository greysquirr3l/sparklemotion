//! Driven adapters: the CSS engine, the CPU rasterizer, and resource loaders.
//!
//! Engine crates are imported only under the `engine` module once it exists.

// T03 spike only: the engine adapter (T06) is the first real user of blitz-html.
// Until then the example is its sole importer, and cargo's unused_dependencies
// lint only counts the library target for a normal dependency.
#[cfg(feature = "document")]
use blitz_html as _;
