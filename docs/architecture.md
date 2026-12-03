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
with a `z-index`, or a non-zero `z-index` on a static flex or grid item (the hoisted visit asks the
item's parent, so the item gets its own push/pop pair; `tests/order.rs` pins it).

Known gaps, all from Blitz's paint tree, none fixed here:

- Blitz does not treat a blend mode, `will-change` or `contain: paint` as a context root, so a
  descendant with a non-zero `z-index` under such a node is ordered against the nearest context
  Blitz knows.
- Blitz hoists an out-of-flow box (absolute, fixed) to the ancestor that contains it. When that
  containing block lies outside a plain `opacity` ancestor, the box paints after the ancestor's
  group, after later in-flow siblings, and without the opacity. Concrete cases: a `position:
  fixed` navbar or modal inside a fading page wrapper (`opacity: .5` on the wrapper): the navbar
  paints at full opacity after everything in the wrapper; a tooltip anchored with `position:
  absolute` to an element outside a faded card, placed in the card: it paints after the card's
  group, at full opacity. The fix is to re-parent hoisted descendants into the nearest
  stacking-context group while walking, and it belongs to T10 and T11 (the paint backends), which
  own composing groups. `tests/order.rs` pins the current order.
- Floats paint after the inline text of the same block. CSS 2.1 Appendix E paints floats before
  the inline content of the block; Blitz lists them after it and the builder keeps Blitz's order.
  It shows only when a float and text overlap (a negative margin) and `tests/order.rs` pins it.
- Vertical writing modes (`writing-mode: vertical-*`) and `unicode-bidi: bidi-override` are not
  honoured: Blitz lays text out horizontally and left to right regardless, so the display list
  has the glyph positions Blitz computed and nothing more.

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
when two blobs or two URLs delivered them. A font's identity is its bytes and face index; its
metadata is read from those bytes, so equal bytes always carry equal metadata. The copy out of
the engine's blob type is kept in a per-document `BlobCache` between builds, so a rebuild costs
one lookup per font or image. The cache never grows past one build: after each build it drops
the copies that build did not use, so a replaced image or a font the page stopped using is freed
by the next build. What stays is one copy of everything the last build referenced, held per
document; a system emoji font copy is over 100 MB and stays for as long as an emoji is on the
page, and a document that is built once and then kept holds its copies until it is dropped. A
blob the image budget cannot hold is refused before it is copied. The budget is
`max_total_image_pixels * 4` bytes.

**Fonts.** `FontData` carries, besides its bytes and face index, `family_name` (the typographic
family from the `name` table, else the family; the name a backend registers the face under),
`weight` (OS/2 weight class, 400 when absent), `style` (`Normal`, `Italic`, or `Oblique { degrees
}`), `is_color` (the file has a `COLR`, `sbix`, `CBDT` or `SVG ` table) and `variations` (the
default instance, one entry per `fvar` axis). A `GlyphRunItem` carries `synthesis`
(`embolden`, `skew_degrees`, from Parley's synthesis for the run) and `variations`, the axis
values the run was shaped with in the axis's user units (`wght` 700, `wdth` 87.5): Parley
gives normalized coordinates, and the builder undoes the `avar` map and the normalization
using the font's own `fvar` axes, rounding to 0.1. Axes at their default are left out, and the
list is shared between runs of one font at the same coordinates. Fonts are read with
`read-fonts`, which checks bounds, so a hostile font file yields defaults and no axes, never a
panic. `FontSynthesisDropped` is now reported only when a run has non-zero coordinates that the
font's `fvar` cannot explain (the file did not parse, or the axis count differs); the run then
keeps its glyphs and loses its axes. Still not carried: OpenType feature settings (`font-feature-settings`,
ligatures are already in the glyph ids), `font-optical-sizing` as a separate flag (it appears
through an `opsz` entry), a named instance, and palettes for colour fonts (`font-palette`).

**Output size.** The list cannot grow past what the limits allow, however much one item carries.
`Limits::max_display_items` (default 1 000 000) caps the item count and `Limits::max_display_payload`
(`LimitKind::DisplayPayload`, default 4 000 000) caps payload units: one per item, one per glyph,
one per shadow layer, one per gradient stop (a unit is a few dozen bytes). Both refuse the build
with a typed `EngineError::LimitExceeded` and stop at the first crossing, before the memory is
allocated: glyph collection stops one glyph past the room left, and a list is charged before it
is kept. A single list is also capped, whatever the limits: shadow layers (text shadow and box
shadow) and background image layers stop at 64, and the layers dropped are the lowest ones (CSS
lists the topmost first); a gradient with more than 256 stops, hints included, is not painted. Each
reports `DiagnosticKind::ListTruncated`. The lists are shared, not copied: a glyph run holds its
shadows as `Arc<[TextShadow]>`, shared by every run of the element, and a gradient's stops are an
`Arc<[ColorStop]>` shared by all tiles of a layer (a layer's tiles are all the same size, so the
gradient is converted once). Box shadow layers are in CSS order, first layer topmost.

**Not represented.** `DiagnosticKind` lists what was skipped: `border-image`, undecodable
images, `image-set()` and other image values, `clip-path: url()` and `path()`, tables' row,
column and collapsed-border painting, variable-font axes the font file does not describe,
`iframe` content, and form control chrome (checkbox, radio, range). `object-position` other
than the centre is turned into a clipped image rectangle. Also reported:

- `BackgroundClipTextUnsupported`: Stylo's servo build drops `background-clip: text` at parse
  time, so the computed style cannot say it was there. The builder reads the document's `<style>`
  text and `style` attributes, matches each rule that declares it (`-webkit-` form included) to
  its elements, and paints none of that element's background: no colour, no layers, so the
  gradient-text idiom keeps its text visible instead of sitting under a solid block. A rule
  reached only through `<link>`, a selector the engine cannot parse, and the `background`
  shorthand with a `text` keyword are not seen and still paint a block.
- `MaskLayersDropped`: only the first `mask-image` layer is applied.
- `ListTruncated`: see Output size.

Not reported because the engine does not do them: vertical writing modes and `unicode-bidi:
bidi-override` (see the known gaps above).

**Documents that were never resolved.** `build_display_list` returns `EngineError::NeedsResolve`
for a document that was never resolved, the same as for one whose tree changed since the last
resolve. Geometry queries on a fresh document still answer with empty boxes. CSS background images are not critical
resources in Blitz, so they appear after the resolve that follows their load.

**Public API shape.** The domain types are the crate's public surface, and `ohmy` is not on
crates.io yet, so the shape is still free to fix. `#[non_exhaustive]` belongs on the public
structs, so a later field can be added without a breaking change. It is not applied yet, because
it is not a uniform change: `Rgba` is built only through its constructors and would take the
attribute unchanged, but `ColorStop`, `BorderSide`, `FillItem`, `ShadowLayer` and `FontMetadata`
are built with struct literals in `crates/ohmy/tests/domain_serde.rs`, which stops compiling with
`E0639` once they carry it. The attribute rejects every struct expression from outside the
crate, including functional update (`..Default::default()`), so each of those needs a constructor
function before the attribute can go on. The enum types stay closed by design: `DisplayItem` is
matched exhaustively so that a new item kind forces every backend and the classifier to handle
it, and the paint task requires a fallback path for every `RasterReason` the classifier can
return. This belongs to the crates.io release task, which owns the public API and runs the semver
check.
