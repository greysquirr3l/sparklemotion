---
title: Quickstart
description: A window, a page, and the CSS that lays it out.
---

The smallest useful app: a window holding one HTML document, with a stylesheet beside it.
The example lives in the repository as
`crates/sparklemotion/examples/document_basic.rs`. The Rust is the same, with a simpler page and
shorter styling.

The examples need the `document` feature, which is off by default. Cargo skips
an example whose required features are off and leaves the binary it built
earlier in place, so build them with `scripts/build-examples.sh`, or with
`cargo build --release --workspace --all-features --examples`. Every example
prints the revision it was built from, so it says which build it is.

```rust
use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use gpui::{App, Bounds, WindowBounds, WindowOptions, px, size};
use sparklemotion::adapters::primary::document::HtmlDocument;

/// The window's application identifier: on Wayland the compositor's "class",
/// which is what its window rules match on.
const APP_ID: &str = "io.github.greysquirr3l.sparklemotion";
/// The window's title: the toplevel title the compositor shows and matches on.
const WINDOW_TITLE: &str = "Sparklemotion";

const PAGE: &str = r#"<!doctype html>
<html>
  <body>
    <main>
      <h1>Hello from Sparklemotion</h1>
      <p>The engine laid this page out and GPUI painted it.</p>
    </main>
  </body>
</html>"#;

const STYLE: &str = r"
html, body { margin: 0; }
body { font: 15px/1.5 system-ui, sans-serif; padding: 24px; }
h1 { font-size: 24px; margin: 0 0 8px; }
";

/// The error the application reports when it cannot start.
#[derive(Debug)]
struct Failed(String);

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for Failed {}

fn main() -> Result<(), Failed> {
    // GPUI's application takes a closure that returns nothing, so a failure
    // that happens while the window opens is carried out of it by hand.
    let failure: Rc<RefCell<Option<Failed>>> = Rc::new(RefCell::new(None));

    gpui_platform::application().run({
        let failure = Rc::clone(&failure);
        move |cx: &mut App| {
            let page = match HtmlDocument::new(PAGE, STYLE, cx) {
                Ok(page) => page,
                Err(error) => {
                    *failure.borrow_mut() = Some(Failed(error.to_string()));
                    return;
                }
            };
            let bounds = Bounds::centered(None, size(px(800.0), px(520.0)), cx);
            let opened = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    app_id: Some(APP_ID.to_string()),
                    ..Default::default()
                },
                |window, cx| {
                    window.set_window_title(WINDOW_TITLE);
                    cx.new(|_| page)
                },
            );
            if let Err(error) = opened {
                *failure.borrow_mut() = Some(Failed(error.to_string()));
                return;
            }
            cx.activate(true);
        }
    });

    failure.borrow_mut().take().map_or(Ok(()), Err)
}
```

Run it with `cargo run`.

## What happens next

The document lays itself out in the window, follows the window's light or dark appearance
through `prefers-color-scheme`, and lays out again when the window is resized. The page
above is HTML and CSS; the window around it is native GPUI, and the two sit side by side in
the same frame.

To change the page from Rust, keep the handle and edit through it. The
[guide on wiring Rust and the page](/sparklemotion/guides/wiring/) has the API.

The [examples](/sparklemotion/getting-started/examples/) show what a real application
looks like: native elements around a document, a document holding a native widget, and the
CSS guides in one window.
