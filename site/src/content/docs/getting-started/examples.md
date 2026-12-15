---
title: The examples
description: What the repository's examples show, and which one to run first.
---

Every example is in `crates/sparklemotion/examples/`, and every one runs against the repository
rather than against a published crate. The quickest way to see what the library does is to
run one.

## A document beside native elements

`document_basic` is the shape most real apps take: a native toolbar, a native sidebar and a
native status bar around one document. The document fills what is left, follows the window's
light or dark appearance through `prefers-color-scheme`, and lays out again when the window
is resized. The toolbar buttons edit the document from Rust: one sets a CSS variable, one
changes a class.

```bash
cargo run -p sparklemotion --example document_basic --features document,raster-effects
```

## The CSS guides

`css_recipes` is the three CSS guides in one window, as tabs. The tabs are native GPUI
elements; the pages behind them are HTML the engine lays out and GPUI paints.

```bash
cargo run -p sparklemotion --example css_recipes --features document
```

## A CSS shell around a native widget

`hybrid_editor` is one document: a CSS grid lays out a toolbar, a sidebar and a main pane,
and the main pane holds a `<gpui-view>` slot. A native GPUI editor is mounted in that slot,
so the editor is a real GPUI widget, with real focus and real key handling, while the shell
around it is HTML and CSS.

```bash
cargo run -p sparklemotion --example hybrid_editor --features document
```

## Pages with their scripts re-created as Rust

`pattern_lab` runs the six Pattern Lab pages in one window. Their scripts are not run: each
one is re-created as a typed Rust handler over the engine's own API. A page does not follow
a link itself; it emits a typed navigate event, and the example decides what to do with it,
against an allowlisted directory.

```bash
cargo run -p sparklemotion --example pattern_lab --features document
```

## The diagnostics

`probe_hostile` runs the one-line documents that used to crash the process and prints what
the engine did with each one. `probe_sweep` sweeps the CSS and table values that used to
reach an abort inside the engine and reports which of them still do.

```bash
cargo run -p sparklemotion --example probe_hostile --features document
cargo run -p sparklemotion --example probe_sweep --features document --release
```

## The spikes

`spike_coexist` parses an HTML string with Blitz, resolves styles and layout, prints the
layout tree, and then opens a GPUI window. `spike_paint` asks what stock GPUI can paint from
a custom `gpui::Element`. They are the experiments the design came out of rather than
examples to copy, and what they found is written down in the repository's
`docs/spikes/`.

## The smallest window

`hello` opens a window through `gpui_platform::application()` and draws one line of text.
It is plain GPUI, with no document and no macro, and it is where the window-opening dance
is shown with nothing else in the way. It also checks for the `font-kit` text system, whose
absence leaves a window with no text in it.
