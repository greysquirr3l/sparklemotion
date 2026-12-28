# sparklemotion

Render desktop UI with GPUI, either from native elements written with an
HTML-like macro or from standards-based HTML and CSS documents.

This is the crate behind Sparklemotion. It is on crates.io as `sparklemotion`,
and a clone with a path dependency works the same way.

```toml
[dependencies]
sparklemotion = { path = "../sparklemotion/crates/sparklemotion", features = ["document"] }
```

GPUI has to be the same GPUI the repository pins, because the crate hands out
GPUI types:

```toml
[dependencies]
gpui = { package = "gpui-pre", version = "=0.3.15" }
gpui_platform = { package = "gpui-pre-platform", version = "=0.3.15", features = ["font-kit"] }
```

## Native mode

`html!` writes GPUI elements in HTML-like syntax and lowers to GPUI's builder
calls at compile time.

```rust
use sparklemotion::html;

html! {
    <div flex="row" gap="8px">
        <button id="save" on_click={|_, _, _| save()}>"Save"</button>
    </div>
}
```

## Document mode

A document is real HTML and real CSS, laid out by the engine (Blitz's DOM and
layout, Stylo's cascade, Parley's text) and painted by GPUI. It is a GPUI
element, so it lives in the tree like any other.

```rust
use sparklemotion::adapters::primary::document::HtmlDocument;

let page = HtmlDocument::new(PAGE, STYLE, cx)?;
```

The document reaches back through a handle, and reports through events:

```rust
let handle = page.handle();
handle.read(cx, |doc| doc.query_selector("h1"));
handle.update(cx, |doc| { /* the DOM's own edits */ });
```

## Features

| Feature | What it turns on |
| --- | --- |
| `document` | The engine. Without it there is no CSS, only the native macro. |
| `quirks-mode` | The quirks-mode rules: a document with no doctype is laid out the way the quirks standard lays it out. They need a patched Blitz, which crates.io does not carry, so the feature is off by default and a published crate lays every document out by the CSS rules alone. |
| `chrome-font-metrics` | The font metrics Chrome computes. On macOS it makes Times, Helvetica and Courier taller than their fonts say, by an amount that depends on the size the font is used at. The rule needs a patched Parley engine, which crates.io does not carry, so the feature is off by default and a published crate lays the text out with the fonts' own metrics. |
| `raster-effects` | The CPU rasteriser for what GPUI cannot draw: filters, blend modes, masks, backdrop filters. |
| `hot-reload` | Reloading a document when its source changes. |
| `serde` | Serialising the display list. |

## Examples

```bash
cargo run -p sparklemotion --example document_basic --features document
cargo run -p sparklemotion --example css_recipes --features document
cargo run -p sparklemotion --example hybrid_editor --features document
```

`document_basic` is a native toolbar, a native sidebar and a native status bar
around one document. `css_recipes` is the three CSS guides in one window, as tabs.
`hybrid_editor` mixes native elements and a document in the same frame.

## Licence

MIT or Apache-2.0, at your option.
