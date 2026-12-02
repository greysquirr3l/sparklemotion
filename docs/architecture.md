# Architecture

ohmy renders desktop UI with GPUI in two ways: natively (GPUI elements written with
the `html!` macro) and as standards-based HTML/CSS documents painted by GPUI. Both can
share a window.

> **Text needs `font-kit`.** An application using ohmy must enable the `font-kit` feature on
> `gpui-pre-platform` (the `gpui_platform` workspace key). Without it GPUI on macOS installs
> `NoopTextSystem` and renders no text. See `docs/dependency-pins.md`. The `hello` and
> `spike_paint` examples print a `[text] NoopTextSystem detected` line when no fonts are
> visible at startup.

## Layers

```text
            +-------------------------------------------+
            | adapters/primary   (GPUI)                  |
            | view, element, paint, input, window        |
            +---------------------+---------------------+
                                  | calls
            +---------------------v---------------------+
            | application        (use cases)             |
            | handlers + the narrow port traits they call|
            +---------------------+---------------------+
                                  | uses
            +---------------------v---------------------+
            | domain             (pure)                  |
            | display list IR, geometry, ids, timing     |
            +---------------------^---------------------+
                                  | implements ports
            +---------------------+---------------------+
            | adapters/secondary (engine, raster,        |
            | resources)                                 |
            +-------------------------------------------+
```

The workspace has three crates under `crates/`:

- `ohmy`: the library, laid out as `src/{domain,application,adapters/{primary,secondary}}`.
- `ohmy_macros`: the `html!` proc macro. No GPUI dependency.
- `ohmy_conformance`: reftest harness and Chrome reference tool. Not published.

Modules use `src/name.rs` next to `src/name/`. There are no `mod.rs` files.

## Layer rules

- `domain` and `application` never import `gpui`, `blitz`, `stylo`, `parley`, `taffy`, or any I/O.
- `blitz`-family crates are imported only under `adapters/secondary/engine`.
- `gpui` is imported only under `adapters/primary`.
- Port traits live in the application handler that calls them (1 to 3 methods each).
  Adapters implement them and do not re-export them.
- Outside input (HTML, CSS, URLs, colors, lengths) is parsed once at the adapter boundary
  into typed domain values.
- Domain and application code are deterministic. Time arrives as a parameter, never from
  `Instant::now()`, so animations can be reftested.

## Feature flags

| Feature | Purpose |
| --- | --- |
| `document` | Blitz-based HTML/CSS engine |
| `raster-effects` | CPU rasterizer for CSS paint GPUI cannot draw |
| `hot-reload` | File watcher for live reload |
| `serde` | Serialization of the display list |

`cargo build -p ohmy --no-default-features` must produce a native-only `html!` build that
links no blitz crates. The flags are declared empty at this stage. Each later task fills
in the dependencies it gates.

## GPUI lineage rule

GPUI comes from crates.io as the `gpui-pre` family:

```toml
gpui = { package = "gpui-pre", version = "=0.3.15" }
gpui_platform = { package = "gpui-pre-platform", version = "=0.3.15" }
```

Code imports `gpui::` and `gpui_platform::`. Never mix GPUI families: no git dependencies
on Zed, no crates.io `gpui` 0.2.x, and no `gpui-fast` crates. Crates.io refuses git
dependencies, and two GPUI copies in one graph produce type mismatches. The pin is exact
because the gpui-pre crates pin each other. See `dependency-pins.md` for bump policy.
