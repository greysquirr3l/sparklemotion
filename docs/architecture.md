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

## Display list builder

`EngineDocument::build_display_list` (in `adapters/secondary/engine/display_list/`) turns a
resolved document into the domain display list. The application layer reaches it through
`application::build_display_list::DisplayListSource`; the handler checks that every font and
image an item names is in the returned table. The domain types it fills are `DisplayList`,
`ResourceTable` and `BuildDiagnostic` (`domain::build_report`).

**Coordinates.** Items are in document CSS pixels. A scroll container's content is already moved
by its scroll offset; the `PushClip` carries a `ScrollRegion` (the offset used and the size of
the scrollable overflow) so the application layer knows the node scrolls, bounds the range and
rebuilds with a new offset. A stacking context's `transform` is a document-space matrix: the
move to the transform origin, the CSS transform, and the move back are already composed.
Viewport scroll is not applied, so `position: fixed` content sits as if the viewport were at the
top; T11 and T12 own it. A text decoration's `offset` is the distance from the baseline to the
top edge of the line, positive downward.

**Painting order.** The builder does not sort. Blitz builds a paint tree after layout, and the
walk reads it: each node lists the children it paints in Appendix E order (in-flow, floats,
positioned `z-index: auto` and `0` in tree order), and each stacking-context root lists the
descendants with a non-zero `z-index` that were hoisted into it, sorted by `z-index`. A box
paints, in this order: stacking-context push, `clip-path` clip, outline, outer box shadows,
background colour and layers (last layer first), inner box shadows, border, overflow clip, its
image, its inline text (inline backgrounds before the run they sit behind), list marker and text
input text, then negative-`z-index` contexts, the paint children, and positive contexts, then the
closing items in reverse.

**Stacking contexts.** An element is wrapped in a push/pop pair when it has `opacity` below 1, a
transform (`transform`, `translate`, `rotate`, `scale`), a filter, a backdrop filter, a blend
mode, a mask, a `clip-path`, `isolation: isolate`, `contain: paint`, a `will-change` for a
property that makes one, `position: fixed` or `sticky`, or `position: relative` or `absolute`
with a `z-index` (or a `z-index` on a flex or grid item). Known gaps, all from Blitz's paint
tree: it does not treat a blend mode, `will-change` or `contain: paint` as a context root, and
it hoists an out-of-flow box to the ancestor that contains it, so an absolutely positioned box
inside a plain `opacity` ancestor paints after that ancestor's group instead of inside it.
`tests/order.rs` pins the second one.

**`border-image` policy: skip with a diagnostic.** The display list has no item for it, and
rasterising a box is not cheap or faithful here (the source can be a gradient or an image that
needs nine-slice scaling). The element keeps its ordinary border and the build reports one
`DiagnosticKind::BorderImageSkipped` entry per document with the first node and a count, so the
host can log it once. A backend task can add an item later.

**Colours.** Stylo's resolved colour (`oklch()`, `oklab()`, `color-mix()`, `color(display-p3 ...)`,
`currentColor`, system colours) goes to sRGB. A colour already inside the cube is unchanged; one
outside is mapped with the CSS Color 4 chroma-reduction algorithm in `domain::gamut`
(`Rgba::gamut_mapped_srgb`), which keeps lightness and hue, not per-channel clamping. Gradient
stops are mapped the same way and carry the interpolation space (sRGB, linear sRGB, Display P3
or Oklab; other spaces are approximated and reported as `GradientSpaceApproximated`).

**Resources.** Fonts and decoded images go into the `ResourceTable` once per distinct content:
the bytes are hashed, a hash match is confirmed byte for byte, and equal bytes get one id even
when two blobs or two URLs delivered them. The copy out of the engine's blob type is kept for
the life of the document, so a rebuild costs one lookup per font or image.

**Not represented.** `DiagnosticKind` lists what was skipped: `border-image`, undecodable
images, `image-set()` and other image values, `clip-path: url()` and `path()`, tables' row,
column and collapsed-border painting, variable-font coordinates and synthetic italic on a glyph
run, `iframe` content, and form control chrome (checkbox, radio, range). `object-position` other
than the centre is turned into a clipped image rectangle. CSS background images are not critical
resources in Blitz, so they appear after the resolve that follows their load.
