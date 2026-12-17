# Architecture

Sparklemotion renders desktop UI with GPUI in two ways: natively (GPUI elements written with
the `html!` macro) and as standards-based HTML/CSS documents painted by GPUI. Both can
share a window.

> **Text needs `font-kit`.** An application using Sparklemotion must enable the `font-kit` feature on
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

- `sparklemotion`: the library, laid out as `src/{domain,application,adapters/{primary,secondary}}`.
- `sparklemotion_macros`: the `html!` proc macro. No GPUI dependency.
- `sparklemotion_conformance`: reftest harness and Chrome reference tool. Not published.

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
| `quirks-mode` | Quirks-mode layout, which needs a patched Blitz (off by default) |
| `raster-effects` | CPU rasterizer for CSS paint GPUI cannot draw |
| `hot-reload` | File watcher for live reload |
| `serde` | Serialization of the display list |

`cargo build -p sparklemotion --no-default-features` must produce a native-only `html!` build that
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

## CSS shim

`adapters/secondary/css_shim` sits in front of the engine, behind the `document` feature, and
imports no Blitz or Stylo crate. The engine adapter runs every author stylesheet and `style`
attribute through it before Stylo sees them. It rewrites pseudo-classes the engine never
matches to mirror attributes, moves dropped properties to `--sparklemotion-*` custom properties, takes
`@starting-style` and `@container` out, and answers `@supports` and the media features Stylo
cannot see from a capability table and the caller's `MediaFeatures`. Edits are byte ranges of
the original text, so CSS with nothing to rewrite passes through unchanged. See
`docs/css-shim.md`.

## Quirks mode

A document with no doctype, or with a doctype from before HTML 4, is a quirks-mode
document: browsers lay it out by the rules of the quirks standard
(<https://quirks.spec.whatwg.org/>) rather than by the CSS rules alone. The two rules that
change a layout are §3.6 (the `html` element fills the viewport) and §3.7 (the `body`
element fills the `html` element), and in quirks mode a page without a doctype comes out
with different block positions.

The engine reads the mode off the doctype the way the HTML parser does
(`adapters/secondary/engine/quirks.rs`), and the rules are applied by the layout, because
they are about the *used* height of the two boxes, which no stylesheet can say. That work is
a patch to Blitz and lives in `third_party/` until it is merged upstream (see
`third_party/README.md`).

The rules are behind the `quirks-mode` feature, which is off by default. They need
the patched Blitz, and crates.io does not carry it, so a crate built against
crates.io's Blitz lays every document out by the CSS rules alone.

The rules fill the viewport, so they apply where there is a viewport to fill. A
document in `Sizing::ContentHeight` mode is laid out into a box of its own rather than into
the viewport — the viewport it is given is the window's height, which stands in for `vh`
units — so the rules do not apply to it and it stays as tall as its content. A document built
from a template (`html_document!`) carries a doctype of its own
(`adapters/primary/document/template.rs`), so it is a standards-mode document. The other
quirks in the standard (the line-height and unitless-length rules, the percentage-height
rule, the table rules) are not implemented.

## Display list builder

`EngineDocument::build_display_list` (in `adapters/secondary/engine/display_list/`) turns a
resolved document into the domain display list. The application layer reaches it through
`application::build_display_list::DisplayListSource`; the handler checks that every font and
image an item names is in the returned table. The domain types it fills are `DisplayList`,
`ResourceTable` and `BuildDiagnostic` (`domain::build_report`).

**Coordinates: the spatial tree and the clip table.** The list is placed, after `WebRender`'s
spatial tree and clip chains (`domain::spatial`). Next to the items it holds a spatial table and a
clip table, and one place per item: the spatial node its coordinates are local to and the
innermost clip that applies to it. Spatial nodes are the root (the viewport), reference frames
(a transformed box), scroll frames (scrollport, content size, current offset) and sticky frames
(insets and constraint rectangle); clips have ids and name their parent clip and the spatial node
their shape is in. `DisplayList::placed` checks that every referenced node and clip exists, that
the root comes first, and that parents come before children, which rules out cycles.

Items are in unscrolled document CSS pixels. A scroll container's content sits under its scroll
frame and the document's content under the document's scroll frame (the viewport scroll), so a
scroll changes one entry of the spatial table and no item. `position: fixed` content whose
containing block is the root sits on the root node and stays put when the document scrolls. A
`position: sticky` box gets a sticky frame; resolving the tree moves it to keep its insets inside
the nearest scrollport without leaving its containing block. An element's place comes from its
containing block, not from where the walk visits it (`display_list/place.rs`), so a box keeps the
clips of its containing block wherever it paints.

Stacking contexts stay as push and pop items, because groups nest for compositing. A
stacking context's `transform` is a document-space matrix: the move to the transform origin, the
CSS transform, and the move back are already composed; the box's reference frame records the
same transform for point mapping. `clip-path` is the clip of the group, opened around it, so it
cuts what the group paints after its filters. The paint backend resolves the tree at paint time:
`DisplayList::resolved` moves every item by its spatial node and opens each item's clip chain as
push and pop pairs, giving the flat list the classifier, the painter and the rasteriser walk.
Clips open when a group starts stay open until it ends; an item inside a group whose own clips do
not include them is clipped by both. A text decoration's `offset` is the distance from the
baseline to the top edge of the line, positive downward.

**Painting order.** The builder does not sort. Blitz builds a paint tree after layout, and the
walk reads it: each node lists the children it paints in Appendix E order (in-flow, floats,
positioned `z-index: auto` and `0` in tree order), and each stacking-context root lists the
descendants with a non-zero `z-index` that were hoisted into it, sorted by `z-index`. A box
paints, in this order: `clip-path` clip, stacking-context push, outline, outer box shadows,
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

**Boxes Blitz lists outside their group.** Blitz lists an out-of-flow box (absolute, fixed) with
its containing block, and a box with a `z-index` with the nearest stacking context Blitz knows,
which leaves out blend modes, `will-change` and `contain: paint`. When an element that forms a
stacking context sits between the box and that list's owner, CSS paints the box inside that
element's group. The walk moves it there: a `position: fixed` navbar inside a fading page wrapper,
or an absolutely positioned tooltip inside a faded card, paints inside the wrapper's group, at its
opacity, before the wrapper's later siblings; a box without a `z-index` comes after the group's
other children, one with a `z-index` among its sorted contexts. `tests/order.rs` pins both.

Known gaps, from Blitz's paint tree:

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
}`), `is_color` (the file has a `COLR`, `sbix`, `CBDT` or `SVG` table) and `variations` (the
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

**Public API shape.** The domain types are the crate's public surface, and `sparklemotion` is not on
crates.io yet, so the shape is still free to fix. `#[non_exhaustive]` belongs on the public
structs, so a later field can be added without a breaking change. It is not applied yet, because
it is not a uniform change: `Rgba` is built only through its constructors and would take the
attribute unchanged, but `ColorStop`, `BorderSide`, `FillItem`, `ShadowLayer` and `FontMetadata`
are built with struct literals in `crates/sparklemotion/tests/domain_serde.rs`, which stops compiling with
`E0639` once they carry it. The attribute rejects every struct expression from outside the
crate, including functional update (`..Default::default()`), so each of those needs a constructor
function before the attribute can go on. The enum types stay closed by design: `DisplayItem` is
matched exhaustively so that a new item kind forces every backend and the classifier to handle
it, and the paint task requires a fallback path for every `RasterReason` the classifier can
return. This belongs to the crates.io release task, which owns the public API and runs the semver
check.

## Paint backend

`adapters/primary/paint` paints a `DisplayList` with stock GPUI. `Painter` walks the list in
order; `DisplayListElement` is the GPUI element a view embeds (it fills its parent, puts the
document origin at its top-left corner and clips to its bounds). The painter lives as long as the
view, shared as `Rc<RefCell<Painter>>`, because it holds what must survive between frames.

**Routing.** `domain::classifier::classify_list` decides each item. Native items map to
`paint_quad` (fills, borders, two-stop linear gradients in sRGB or Oklab, with circular corner
radii), `paint_drop_shadows` and `paint_inset_shadows`, `paint_glyph` and `paint_emoji`,
`paint_image`, and `paint_path`. A rectangular clip is a content mask. Opacity is carried down as a
multiplier and folded into each primitive's colours. What GPUI cannot draw goes, whole, to a
`RasterPort` when one is attached: one primitive, or a clip or stacking context from push to pop.
The port speaks domain types only (it is implemented by the `raster-effects` adapter, T10), so it
returns straight-alpha RGBA pixels and a rectangle in document pixels.

**Without a rasteriser.** Every raster reason has a native approximation, reported once per kind
for the painter's lifetime through `Painter::take_report` (`DegradedKind::Approximated`): a
multi-stop linear gradient keeps its first and last stops, a radial or conic gradient becomes the
average of its stops, a border with different side colours becomes one quad per side, other
border styles are drawn solid, elliptical radii use the shorter axis, a rounded or path clip
becomes its bounding box, group opacity fades each primitive, and filters, blend modes, masks and
transforms are ignored. A port that returns nothing gets the same approximation, reported as
`RasterFailed`.

**Classifier changes from T09.** Opacity on a context whose only primitive is an image is raster
(`RasterReason::ImageOpacity`): `paint_image` has no opacity argument and the element opacity it
reads is crate-private to GPUI. A text shadow without blur is native: it is the run again, offset
and recoloured.

**Caches.** Resource ids are per table, so the caches key on the identity of the bytes (the
`Arc` the engine keeps between builds) and hold a clone so the address cannot be reused. Images
are decoded once (BGRA, the file's orientation applied, failures cached too) and an image no
frame used is released with `Window::drop_image` at the end of the next frame. `Painter::stats`
counts frames, font registrations, image decodes, raster images and raster cache hits, which is
how the tests prove that an unchanged frame creates nothing.

**Raster cache (T10).** The painter, not the rasteriser, owns the cache, because only the painter
can keep the `Arc<RenderImage>`: a hit costs no rasterisation, no decode and no new atlas tile.
`RasterPort` stays one method; the port is a pure function of its request. The key
(`RasterKey`) is a content hash of the part, measured from the corner of the area it covers and
quantised to 1/256 CSS px, plus the reason and device scale. Content that only moved keeps its
key, and the raster is placed at the new position. Resource ids are per table, so the key mixes
in the address of each referenced font's and image's bytes, and the entry holds those `Arc`s so
the address cannot be reused while the key exists. Entries live under a budget (512 entries,
64 MiB by default). An entry the current frame drew is never evicted. The others go least
recently used first, and an evicted image is dropped from GPUI's atlas at the start of the next
frame, after the frame that last used it has been presented. GPUI snaps `paint_image` bounds to
device pixels itself (`Window::snap_bounds`), so a raster sized in whole device pixels lands 1:1
at a fractional CSS position. Tests: a 118-hexagon table with one cell hovered rasterises one
part, and leaving the cell rasterises none. Ten simulated seconds of an animated blur (a new
raster every frame) keep the cache within its budget, leave at most the budget in GPUI's atlas
(checked with `has_image_atlas_entry`), and show the element in every sampled frame.

**Backdrops (T10).** GPUI cannot read back what it has drawn, so a blend mode or backdrop
filter can only see a backdrop that is inside its own raster. The classifier therefore
rasterises the group the effect reads from: the nearest enclosing stacking context for
`mix-blend-mode` (every stacking context is an isolated group, CSS Compositing 1, 3.1), the
nearest backdrop root for `backdrop-filter` (filter, opacity below 1, mask, blend mode or
backdrop filter, Filter Effects 2, 4). With no such ancestor the backdrop is the page, which no
part holds: the rasteriser refuses it and the painter draws the native approximation (normal
blending, no backdrop filter) and reports `RasterFailed`. Rasterising the whole page in that case
was rejected: it would redraw and re-key the page on the CPU whenever anything on it changed.
`PushStackingContextItem::border_box` carries the element's border box and radii, which clip the
filtered backdrop.

**Rasteriser choice (T10).** The `raster-effects` adapter uses tiny-skia 0.12 rather than
vello_cpu. The grounds are dependency and fit, not a speed comparison: no vello_cpu benchmark
was run, because vello_cpu is not in the lock file and measuring it would mean adding and vetting
a new crate family. tiny-skia was already in `Cargo.lock` through resvg (gpui-pre), so the
feature adds no crate (ttf-parser, for glyph outlines, is likewise already locked). It builds on
stable 1.100.1, stores premultiplied RGBA8, which is what the painter hands GPUI after
demultiplying, and offers the pieces the effects need: paths with even-odd and winding rules,
anti-aliased coverage masks (clips, `mask-image` alpha and luminance), the W3C blend modes, and
pixmap compositing with opacity. What it lacks is done here on top of it: gradients are
sampled densely so stops interpolate premultiplied in the gradient's colour space (tiny-skia
interpolates straight sRGB); `blur()` is the spec's three box blurs on premultiplied pixels;
colour filters demultiply, apply their matrix and premultiply as explicit steps; and 3D
transforms with perspective, which tiny-skia's affine pipeline cannot draw, are drawn flat and
resampled through the inverse plane homography. If a raster effect misses the frame budget, the
plan's answer is the GPU path (IMPLEMENTATION_PLAN, the GPUI fork task), not a second CPU
rasteriser; a vello_cpu comparison is worth running only if profiling shows tiny-skia itself is
the cost.

**Rasteriser coverage (T10).** Drawn: fills (solid, multi-stop, radial, conic, repeating),
borders (solid; other styles drawn solid), box shadows (outset and inset, spread-adjusted radii,
blur sigma = radius / 2), paths, images (`object-fit`, centred, rounded), text from glyph outlines
(variable axes, synthetic bold and italic, decorations, text shadows), rect, rounded and path
clips, group opacity, all `filter` functions, `mask-image`, `mix-blend-mode`, `backdrop-filter`,
2D transforms and perspective. Refused, so the painter approximates: colour-font text, content a
transform puts behind the viewer, a filter under a skew or uneven scale, a context with both
`filter` and `backdrop-filter`, and a blend or backdrop filter whose backdrop is the page.
Not modelled: `backface-visibility` and `transform-style: preserve-3d` (each 3D context is
flattened). The numerics T10 left open were settled against Chrome by the conformance harness
(T20, `chrome/effects/`): colour filters run on sRGB-encoded values, as Chrome's do (every
function in `filters-color.html` matches); `drop-shadow()` uses its blur as the deviation
(its falloff in `filters-blur.html` matches within one level), unlike `box-shadow`, whose blur
is twice the deviation on both routes; and a backdrop filter reads only what lies behind the
border box, reflected at its edge (`backdrop-filter-root.html`: reflecting leaves 1,879 pixels
more than 2 levels off, repeating the edge pixel 14,192, the earlier fade 18,543).

**Fonts.** A glyph run carries Parley's glyph ids for one exact face (bytes and index), and GPUI
finds a face only by family, weight and style. Measured on macOS: two faces can share all three
(Hoefler Text and Hoefler Text Ornaments, both typographic family "Hoefler Text"); GPUI's
`load_family` skips faces without an `m` glyph (Geeza Pro, Apple Color Emoji); `resolve_font`
falls back to a default font instead of failing; `add_fonts` loads only face 0 of an in-memory
collection; and some installed families (Times) resolve without being in `all_font_names`. So a
face is trusted only after a check: GPUI must shape each probe character (Latin, Arabic-Indic
digits, Hebrew, kana, Han, emoji, whichever the face maps) to the glyph id the face's own `cmap`
gives (`read-fonts`, now a regular dependency). The registry tries the face's own weight and style,
then the family's other weights and styles, then the face GPUI's font fallback draws the probes
with, looks the family up in place before copying any bytes, and registers the bytes only when the
family is unknown. A face that matches nowhere is drawn from its own outlines (`FontDrawnAsOutlines`): the painter
has the face's bytes and the engine's glyph ids and positions, so it fills one GPUI path per run with
the non-zero rule, because ids of one face drawn in another are the wrong glyphs. That covers the
Arabic, Devanagari and emoji-only faces the text systems skip as primary fonts (on Linux,
cosmic-text skips them and its fallback picks another face than the engine did). It gives up
hinting, subpixel glyph variants and synthetic bold. A colour face has no outlines to draw and stays
`UnresolvedFont`, not drawn. Synthetic bold and oblique
(`FontSynthesisDropped`) and variable-font axis values (`FontVariationsDropped`) cannot be applied
when GPUI paints a glyph by id, so the glyphs are drawn without them and reported.

**What the tests prove (macOS).** The paint tests run GPUI's `HeadlessAppContext` with the real
CoreText text system (`gpui-pre-apple`'s `AppleTextSystem`, built directly because the Mac
platform must be created on the main thread) and the headless Metal renderer, and read real
pixels back: fills with radii, the CSS gradient angle, Oklab against sRGB interpolation, borders
(dashed with round corners included), shadows, clips, opacity, wide-gamut colours, images by
`object-fit`, the raster port, missing resources, frames at 1x and 2x, and an unchanged second
frame. With `document`, Parley's glyph ids and pen positions are compared with GPUI's shaping of
the same text for Helvetica, Times, Georgia, Menlo, Helvetica bold and oblique, a Baskerville
ligature and Geeza Pro Arabic (ids identical; Arabic positions within 1 px, Latin within 0.5 px),
and emoji are checked to paint in colour. Other platforms compile the backend and run its unit
tests only.

**Known gaps.** Images and colour emoji cannot be faded natively. A document font that shares its
family with an installed font is checked against the installed one and stays unresolved if they
differ, and a document font that is a later face of a collection cannot be registered. When the
engine picks a face GPUI cannot match, the run is reported and not drawn.

## Document view

`adapters/primary/document` is the GPUI view that shows a document (feature `document`).
`HtmlDocument` is an entity that implements `Render`; it holds the document model in an entity
of its own (`DocumentModel`, which owns the `EngineDocument`, the stylesheets added so far and the
presenter) and the `Painter`, shared with the `DocumentElement` it renders each frame. With
`raster-effects` the painter gets the CPU rasteriser.

**Frames.** `DocumentElement` takes part in GPUI layout like any element: `Sizing::Fill` fills
its parent and uses that size as the viewport, `Sizing::ContentHeight` asks
`request_measured_layout` for the document's height at the offered width. In prepaint it reads
the viewport, the scale factor and the window appearance (`prefers-color-scheme`), and calls the
application's `present_frame::Presenter` through the `FrameEngine` port. The presenter keeps the
last frame (the placed list, the flat list resolved from it, the resources) and hands it back
while the media features, the edit revision and the clock-driven state are unchanged; new media
features are one `set_media`, one resolve and one build. A resolve that leaves an animation
running or a resource just answered (`EngineDocument::has_pending_resources`) asks for another
frame, and the element requests an animation frame. Paint hands the flat list to the painter at
the element's origin, clipped to its bounds. `tests/document_idle.rs` measures an idle frame with
dhat: no resolve, no build, and presenting allocates no more than an empty entity update.

**API.** `HtmlDocument::new(html, css, cx)` and `with_options` (base URL, loader, limits,
capability table, raw CSS), `set_html` (the stylesheets added so far are kept), `add_stylesheet`,
`set_variable` (a custom property on the root), and `handle()`, a `DocumentHandle` that reads and
edits the `EngineDocument` away from the view; an edit marks the next frame stale. The view
emits `DocumentEvent`s: `Presented`, `ResourceFailed`, `Failed`. Input is described under
"Document input".

**Flex trap.** A document in a flex column needs `min_h_0().flex_1()` on its parent, or a tall
document grows the column instead of being clipped to it; `examples/document_basic.rs` shows the
layout.

## Native views in slots

A document reserves a box for a live GPUI view with `<gpui-view name="..">` (or `<@{view} />`
in `html_document!`), after WebRender's iframe item: the display list carries a
`DisplayItem::Slot { node, rect, slot }` and the view arrives separately.

**Layout.** A user-agent rule makes `<gpui-view>` a block and hides its children
(`engine/shim.rs`). CSS sizes it like any box. `HtmlDocument::mount_with_size` gives it a size of
its own through a generated sheet of `:where(gpui-view[name=..])` rules, which any author rule
that sizes the box overrides, as an image's natural size would be (`engine/slots.rs`).

**Frames.** The builder emits the slot at the element's content step, after its background and
border. In prepaint, right after presenting the frame, `document/slots.rs` lays each mounted view
out at its slot's box with `prepaint_as_root`, so a view follows a layout change in the frame
that made it, with no lag. Each name is placed once, at its first slot in paint order.

**Stacking order.** `Painter::paint_with_slots` walks the flat list and paints the view when it
reaches the slot, inside the clips open there, so content later in the list (a positioned box, a
higher `z-index`, a later sibling) paints above the view and earlier content below it. The view
also takes the opacity of the groups it sits in. Limits, where the interleaving is not exact:

- transforms, filters, blend modes and masks of the groups around a slot do not reach the view:
  it is painted upright at the transformed box's position;
- a slot inside a group the classifier rasterises is not drawn into the raster; it paints after
  the group, above it, so content of the group that should cover the view does not;
- a view paints in one GPUI layer; anything it paints with `deferred` or its own overlays sits
  above the whole document.

**Input and focus.** The view's wrapper blocks the mouse for what is under it but not the wheel
(`block_mouse_except_scroll`): a click on the view does not reach the document, which therefore
does not take focus back, and a wheel over a view that does not scroll still scrolls the
document. Its hitboxes are clipped like its paint. Keys go to the focused view first and bubble
into the document's key context, so Tab from a view moves to the document's next stop. Content
the document paints above a view does not block the view's hitboxes.

Tests: `slots_*` in `document/slots_tests.rs` (layout, same-frame resize, clicks and focus,
sizes) and `document/tests.rs` (pixels: stacking order and group opacity, macOS).
`examples/hybrid_editor.rs` is a CSS grid shell around a native editor.

## Document input

`adapters/primary/document` turns GPUI input into document state and typed DOM events (T12).

**Scrolling without a rebuild.** A wheel or trackpad delta goes to the innermost scroll frame
under the pointer and chains outwards at its ends (`domain::scroll::scroll_target`, which reads
only the spatial table). `Presenter::scroll` moves that frame's offset in the last frame and
resolves the flat list again: no resolve and no display list build, which the 2,000-node test
counts. The engine's offsets follow (`EngineDocument::scroll_to`, `scroll_viewport_to`), so hit
testing and the next build agree. Sticky offsets are computed when the tree is resolved
(`domain::spatial::sticky_shift`, property-tested). Scroll state (offset and range) is exposed
per element for scroll timelines, and overlay scrollbar thumbs (`domain::scrollbar`) are painted
over each overflowing scroll container.

**Scrolling to a place.** A scroll that goes to a position rather than moving by a delta — Home,
End, and `HtmlDocument::scroll_to` — takes the innermost scroll frame under the pointer
(`domain::scroll::frame_at`) and moves it to the place (`domain::scroll::scroll_to`,
`Presenter::scroll_to`). A container that snaps takes the position nearest to that place, and a
scroll to a place passes over the areas marked `scroll-snap-stop: always`, which a scroll by a
delta does not.

**Pointer.** The element inserts a hitbox in prepaint and registers mouse listeners in paint.
The engine's `node_at_point` finds the element; `:hover` and `:active` are set on it and its
ancestors (`application::set_environment::move_pointer_state`), and the CSS `cursor` maps to
GPUI's cursor. Handlers registered by selector (`on_click`, `on_submit`, `on_input`,
`on_change`, `on_drag_start`, `on_drag_over`, `on_drop`) bubble from the target. A state change
restyles only the element, plus the ancestors Stylo flagged as `:has()` anchors.

**Keyboard and focus.** The view tracks a GPUI `FocusHandle` that is a tab stop, so focus moves
between native views and documents. Inside, the tab order is HTML's (`domain::focus`). Keyboard
focus sets `:focus` and `:focus-visible`, a click only `:focus`, and the shim's mirror gives
`:focus-within` to every ancestor. Keys are GPUI actions in the `HtmlDocument` key context
(`keys::bind_keys`): Tab, Shift-Tab, Enter and Space, arrows, Page Up and Down, Home, End, and
copy. Keyboard focus scrolls the element into view below the document's `scroll-padding-top`.

**Selection, drag and drop.** Blitz keeps the text selection; the builder paints its boxes behind
the text. Drag and drop uses the wrapper's GPUI `on_drag` and `on_drop`: a press in a
`draggable=true` element arms a drag with a `Render` preview, other drags are cancelled so text
selection works, and `ExternalPaths` from the system arrive as drop events with paths.

**Intersection observers.** `domain::intersection` gives the ratio and threshold band; observers
are evaluated after a build and after a scroll, never on an idle frame, and their callbacks run
after the frame.

## Font context

fontique 0.12 (Parley's font collection; 0.13 is the same) gathers macOS font files into a
`HashSet<PathBuf>`, so a family whose faces come from several files lists them in a new order
each time a collection is built, and a tie on width, style and weight across files was decided at
random: `font-family: Hoefler Text` laid out with Hoefler Text in one run and Hoefler Text
Ornaments in the next. `engine/fonts.rs` builds each document's `FontContext` itself (Blitz takes
one through `DocumentConfig::font_ctx`): system fonts and Blitz's bullet font, as Blitz's default
does, plus the files of every family that ties across files registered again in a fixed order,
which hides the randomly ordered system family. The order is the file whose face has the most
glyphs first (a text face before an ornament or symbol companion), then the path. The families
are found once per process; on a stock macOS install they are Hoefler Text, `.SF NS Mono` and
Apple Braille (about 3 MB of font files, held for the life of the process). Families whose tied
files are byte-identical copies are skipped, and so is a family whose file also holds another
family's faces. Ties inside one `.ttc` were already stable.

## Window integration

`adapters/primary/theme.rs` and `adapters/primary/document/{theme,window,top_layer,hot_reload}.rs`
connect a document to its window and to the native views around it.

**Theme.** `domain::theme::Theme` is one palette (canvas, surface, elevated, overlay, text,
muted text, border, accent, the text on the accent, radius) with `light()` and `dark()`. The
primary adapter keeps it as a GPUI global (`set_theme`, `theme(cx)`); native views read it
directly, and every `HtmlDocument` observes the global and writes it to its root as `--theme-*`
custom properties, so one call restyles both. `register_fonts` hands font bytes to GPUI's text
system and to the engine's font context (`engine::register_font`), so documents and native
text resolve the same bundled family.

**Titlebars and materials.** `transparent_titlebar()` gives the window options for a document
that draws its own titlebar; `--window-controls-inset` on the root tells the CSS how much room
the traffic lights need. `app-region: drag` (and `-webkit-app-region`) become
`domain::window::AppRegion`s; `drag_areas` subtracts the `no-drag` boxes from the `drag` ones,
and the element inserts each remaining rectangle as a `WindowControlArea::Drag` hitbox.
`<meta name="sparklemotion-window-material" content="..">` (`transparent`, `blurred`, `mica`,
`mica-alt`) selects the window's background appearance; a material over an opaque canvas
shows nothing, and the view warns about it. The root also carries
`data-sparklemotion-window-inactive`, `-fullscreen` and `-hidden`, and the view emits `ActiveChanged`,
`VisibilityChanged` and `FullscreenChanged`. `request_fullscreen(node)` marks the element with
`data-sparklemotion-fullscreen-element`, which a UA rule stretches over the window.

**Top layer.** Open popovers and modal dialogs live in `engine/top_layer.rs`. The engine keeps
the list in opening order and mirrors the state into attributes the CSS shim maps to
selectors: `:popover-open` to `[data-sparklemotion-popover-open]`, `:open` to `[data-sparklemotion-open]`,
`::backdrop` to a `<sparklemotion-backdrop>` sibling inserted after a modal dialog. `popovertarget`
buttons, light dismiss (a press outside every open auto popover) and Escape (`Dismiss`, bound in
the `doc` key context) are handled there too; the view exposes `show_popover`, `hide_popover`,
`show_modal` and `close_dialog`. The display list builder skips top-layer elements in the
normal walk and visits them afterwards, oldest first, so they paint above everything and
outside their ancestors' clips and groups. The view splits the frame at the first top-layer
item: `DocumentElement` paints the part before it, clipped to its bounds, and the rest goes to
`window.defer_draw` as a `TopLayerElement` (laid out as a root first, as GPUI requires), so it
paints above native elements drawn after the document and may overflow the document's box. Its
`BlockMouse` hitbox occludes what lies beneath, and the document's input handlers treat it as
part of the document. Limits: a native view in a slot inside a top-layer element is not painted
there, and a modal dialog does not make the rest of the document inert.

**Anchor positioning.** Stylo's servo build drops anchor positioning, so the shim moves
`anchor-name`, `position-anchor` and every inset or size that uses `anchor()` or
`anchor-size()` to `--sparklemotion-*` custom properties. After layout, `engine/anchors.rs` resolves
them for each top-layer element against its anchor's box (by `position-anchor`, else the
button that opened it), writes the pixel values inline and lays out once more; scrolling
re-resolves while an element is anchored. Elements outside the top layer, `position-area` and
`position-try` are not supported.

**`:has()` across siblings.** Blitz snapshots only the element whose attribute or state
changed. `restyle_has_anchors` therefore also marks the earlier siblings of the element and of
each ancestor that Stylo flagged as `:has()` anchors, so `.split:has(+ :popover-open)`
matches again when the popover closes.

**Hot reload** (feature `hot-reload`). `watch_stylesheet(path, cx)` polls the file every 250 ms
for a new size or modification time and replaces the stylesheet it added, in place, keeping
its position in the cascade.

## Conformance harness

`crates/sparklemotion_conformance` (T20, not published) measures how close Sparklemotion's pixels are to a
browser's. `tests/conformance.rs` renders every fixture offscreen through GPUI's
`HeadlessAppContext` with CoreText and the headless Metal renderer, at scale 1, compares the
pixels with a per-fixture tolerance in WPT's `<meta name=fuzzy>` form, writes the actual,
expected and diff images of a failure to `target/tmp/conformance/`, and generates
`docs/conformance.md` with pass rates per area. It fails when a fixture listed in
`expected-passes.txt` stops passing, or when the document or the list is stale;
`SPARKLEMOTION_BLESS=1` rewrites both (and the paint references) from the run. Rendering is
deterministic: the test clock stays put, and `tests/harness.rs` checks that two renders of a
page, in one app and in two, are identical. The renderer and the tests are macOS-only; on
Linux and Windows the crate compiles and `Renderer::new` reports that it cannot render.

Three kinds of fixture, each its own area or set of areas:

- **WPT** (`fixtures/wpt/`): 25 static reftests per area from `css-backgrounds`,
  `css-borders`, `css-flexbox`, `css-grid`, `css-text`, `css-transforms`,
  `css-transitions` (it has one), `filter-effects` and `compositing`, copied by `import_wpt`
  from a WPT checkout with their stylesheets, images and fonts. Tests that run script, wait
  (`reftest-wait`), use frames, inline SVG or remote resources, or chain references are
  skipped; the rest are sampled evenly in path order, so a re-import of one commit picks the
  same tests. Root-relative URLs are rewritten relative to each file, because the harness's
  `FileLoader` serves one directory with no server. Test and reference are both rendered by
  Sparklemotion and compared exactly before the tolerance, as WPT compares them in a browser. Font
  files never enter git (`.gitignore`), so the import lists the ones it used in
  `wpt/FONT-FILES` and `fetch_wpt_fonts` downloads exactly those from WPT at the recorded
  commit, applying the same URL rewrite; the tests fail and name that command when one is
  missing, rather than run on fallback fonts. What is downloaded is checked against
  `wpt/FONT-CHECKSUMS`, so the bytes the fixtures load are the bytes the repository records.
- **Chrome** (`fixtures/chrome/<area>/`): Sparklemotion's own pages, compared with screenshots that
  `chrome_refs` takes with Chrome's own headless `--screenshot` (no CDP client, so no new
  crates), at scale 1 in sRGB. Headless Chrome lays out at least 500 px wide whatever the
  window size and crops the screenshot, so the tool refuses narrower viewports. Skia and Metal
  round 8-bit blending differently, so a channel 2 levels off or less does not count
  (`compare::RENDERER_NOISE`). Headless Chrome 158 paints a copy of the page's top over the
  last rows of every screenshot, a band whose height moves from run to run, so the tool paints
  over it (`chrome::repair` copies the row above the band down over the last 32 rows) and
  leaves those rows out of the comparison (`compare::compare_above`); the two pages with a
  backdrop filter are still refused, because Chrome's backdrop blur is not the same picture
  twice. `effects/` covers what T10 rasterises: fills and gradients,
  borders, clips, opacity, every filter function, masks, blend modes, backdrop filters at the
  page root and inside a backdrop root, Ahem text with shadows, 3D transforms, box shadows
  and images.
- **paint** (`fixtures/paint/`): display lists serialised with the `serde` feature, like
  WebRender's wrench scenes, painted by `DisplayListElement` with no HTML or layout, so a
  failure is a paint regression and not an engine one. The images a list uses are PNG files
  named by path. `paint_scene` writes a fixture from a text-free page under `paint/src/`.
  Each list is painted through the raster route, which the reference comes from, and the
  native route, reported beside it.

What the first runs found and fixed in Sparklemotion: a scale change alone left Blitz's scrollable
overflow and element transforms at the old scale (every page showed scrollbars after the test
window went from scale 2 to 1, and a box moved with `translateX(30px)` moved 15 px), so
`set_media` now damages every node when the scale changes; the raster cache key hashed seven
colour filters by amount alone, so `contrast(0.4)` reused `opacity(0.4)`'s pixels; native box
shadows passed the CSS blur radius where GPUI takes the deviation; and backdrop filters
filtered the whole layer before cutting it to the border box.
