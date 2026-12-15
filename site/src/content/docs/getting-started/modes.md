---
title: Two ways to write the UI
description: Native elements with the html! macro, or a real HTML and CSS document.
---

Sparklemotion has two modes, and an app can mix them.

## Native mode: the `html!` macro

`html!` writes GPUI elements in HTML-like syntax. It lowers to GPUI's builder calls at
compile time: there is no virtual DOM, no CSS runtime and no method registry, so rustc
decides whether every call is valid.

```rust
use sparklemotion::html;

html! {
    <div flex="row" gap="8px">
        <button id="save" on_click={|_, _, _| save()}>"Save"</button>
    </div>
}
```

Use it for the chrome around a document, or for a whole app when CSS is not needed. The
[macro reference](/sparklemotion/guides/html-macro/) has the whole grammar.

## Document mode: HTML and CSS

Document mode is the engine: real HTML, real CSS, laid out by Blitz and Stylo, painted by
GPUI.

```rust
use sparklemotion::html_document;

html_document! {
    <main>
        <h1>"Hello"</h1>
        <p>"A paragraph of text."</p>
    </main>
}
```

The macro evaluates to plain data, and `HtmlDocument::from_template` mounts it. Rust
handlers bind to elements with `on:click={..}`, and CSS in a `<style>` element is checked
for syntax errors while the crate compiles.

```rust
html_document! {
    <main>
        <button on:click={|event, window, app| submit(event, window, app)}>"Send"</button>
    </main>

    <style>
        "main { padding: 24px; }
         button { font: inherit; }"
    </style>
}
```

## Mixing them

A document can hold a live GPUI view in a slot that CSS lays out:

```rust
html_document! {
    <main>
        <gpui-view name="map">"the slot"</gpui-view>
    </main>
}
```

`HtmlDocument::mount("map", view, cx)` puts a native view in the slot. The view inherits
the clips and the opacity around it, takes clicks and focus, and the wheel still scrolls
the document under it.

The usual shape of a real app is the third one: native GPUI for the window furniture, a
document for the content, and the two in the same frame. The
[quickstart](/sparklemotion/getting-started/quickstart/) shows a document in a window, and
the repository's `document_basic` example adds a toolbar, a sidebar and a status bar
around it.
