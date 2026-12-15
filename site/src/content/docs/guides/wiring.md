---
title: Wiring Rust and the page
description: The handle, the events, and the edits a Rust side makes to a document.
---

A document is a GPUI element, so it lives in the tree like any other. Rust reaches it
through a handle, and it reports back through events.

## The handle

`HtmlDocument::handle()` gives a `DocumentHandle`, which works from anywhere: another
window, a background task's owner, a menu.

```rust
let handle = page.handle();

// Read: query the engine document without changing it.
let title = handle.read(cx, |doc| {
    doc.query_selector("h1").ok().flatten().and_then(|node| doc.text_content(node).ok())
});

// Edit: change the document, and a new frame is scheduled.
handle.update(cx, |doc| {
    let node = doc.query_selector("main")?.ok_or(EngineError::NodeNotFound(0))?;
    doc.toggle_class(node, "compact", Some(true))
});
```

```rust
handle.read(cx, |doc| { .. })     // queries
handle.update(cx, |doc| { .. })   // edits
handle.present(media, cx)          // the frame for a set of media features
handle.frame(cx)                   // the frame painted last
handle.scroll_state(cx, node)      // what a scroll timeline reads
handle.query_selector(cx, "h1")    // a node, by selector
handle.restart_class(cx, node, "name", None)  // restart an animation
```

The edits the engine document takes are the DOM's own: `set_attribute`,
`remove_attribute`, `toggle_attribute`, `add_class`, `remove_class`,
`toggle_class`, `set_style_property`, `remove_style_property`, `set_text`,
`append_element`, `append_text` and `remove`. Every one of them takes a `NodeId`,
which comes from `query_selector` or from an append.

## The events

A document is an event emitter. Subscribe to it the way you subscribe to any GPUI entity:

```rust
cx.subscribe(&page, |_shell: &mut Shell, _, event: &DocumentEvent, cx| {
    match event {
        DocumentEvent::Presented { revision } => { .. }
        DocumentEvent::ResourceFailed(error) => { .. }
        DocumentEvent::Failed(error) | DocumentEvent::Warning(error) => { .. }
        DocumentEvent::VisibilityChanged(visibility) => { .. }
        DocumentEvent::ActiveChanged(active) => { .. }
        DocumentEvent::FullscreenChanged(fullscreen) => { .. }
    }
    cx.notify();
})
.detach();
```

`Presented` means a frame was built: after an edit, a resize, an appearance change or an
animation step. `Failed` means the engine could not present a frame and the last good
frame stays on screen. `Warning` means the document asked for something that does not
work as written, and it still renders.

## Handlers on the page

Handlers bind to elements in the document, and they receive the event, the window and the
application:

```rust
page.on_click("button.send", |event, window, app| { .. }, cx);
page.on_submit("form", |event, window, app| { .. }, cx);
page.on_input("input[name=email]", |event, window, app| { .. }, cx);
page.on_change("input[name=email]", |event, window, app| { .. }, cx);
page.on_navigate("a", |event, window, app| { .. }, cx);
page.on_drop("body", |event, window, app| { .. }, cx);
page.on_drag_start("img", |event, window, app| { .. }, cx);
page.on_drag_over("body", |event, window, app| { .. }, cx);
```

The engine owns the form state: it keeps each field's value, tracks whether the reader has
interacted, and answers `:user-valid` and `:user-invalid` from the constraint
validation it does.

## The view's own edits

A few edits belong to the element rather than to the engine document:

```rust
page.set_html("<p>new markup</p>", cx);
page.add_stylesheet(".x { color: red }", cx);
page.set_variable("--accent", "#415f91", cx);
page.scroll_to(node, point, cx);
page.selected_text(cx);
page.focused(cx);
page.stats(cx);
```

`set_variable` writes a custom property on the root, which is how a theme changes from
Rust without the page knowing.
