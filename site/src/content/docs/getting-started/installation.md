---
title: Installation
description: Add Sparklemotion to a Rust desktop app, with the GPUI release it expects.
---

Sparklemotion is a Rust library. It renders desktop UI with GPUI: either native elements
written with an HTML-like macro, or standards-based HTML and CSS documents laid out by its
own engine.

## The crate is not published yet

The library is not on crates.io. It lives in this repository, so a clone and a path
dependency is the way in:

```toml
[dependencies]
sparklemotion = { path = "../sparklemotion/crates/sparklemotion", features = ["document"] }
```

## GPUI has to be the same GPUI

Sparklemotion hands you GPUI types: `HtmlDocument` is a GPUI element, it implements
`Render`, and its events are GPUI events. An app that depends on a different build of GPUI
gets types that do not match, and the compiler says so in ways that take a while to read.
The repository pins one exact release of the GPUI family, so an app uses the same one:

```toml
[dependencies]
gpui = { package = "gpui-pre", version = "=0.3.15" }
gpui_platform = { package = "gpui-pre-platform", version = "=0.3.15", features = ["font-kit"] }
```

The `font-kit` feature is not optional in practice. Without it GPUI installs a text system
that draws no text, and the window comes up blank.

## The toolchain

Rust 1.100.1 or newer. The repository pins it in `rust-toolchain.toml`.

## Feature flags

| Feature | What it turns on |
| --- | --- |
| `document` | The engine: Blitz's DOM and layout, Stylo's cascade, Parley's text. Without it there is no CSS, only the native macro. |
| `quirks-mode` | The quirks-mode rules: a document with no doctype is laid out the way the quirks standard lays it out. They need a patched Blitz, which crates.io does not carry, so the feature is off by default and a published crate lays every document out by the CSS rules alone. |
| `raster-effects` | The CPU rasteriser for what GPUI cannot draw: filters, blend modes, masks, backdrop filters. |
| `hot-reload` | Reloading a document when its source changes. |
| `serde` | Serialising the display list. |

`document` is the one that matters for a page of HTML. `raster-effects` matters for a
blur, a mix-blend-mode or a mask.
