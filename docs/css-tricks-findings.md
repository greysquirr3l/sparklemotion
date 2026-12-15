# What Sparklemotion needs to render the Ania Kubow CSS walkthroughs

Source: the 80 walkthroughs in `~/Projects/other/ania-kubow-walkthroughs/walkthroughs/`
(7 Jun to 7 Dec 2026). Each one's "Full example" page was rendered through Sparklemotion at `HEAD`
(`ebe5a49`, without the uncommitted T21 work) and through headless Chrome, at 800x600, scale 1,
then compared by eye side by side. Every bug below was cut down to a minimal page and checked
again; "likely location" means the code was read but not changed.

## How it was checked, and its limits

- Sparklemotion: `sparklemotion_conformance::render::Renderer::html` (the T20 harness path: headless Metal,
  CoreText, `HtmlDocument::capabilities()`, raster effects on). Engine diagnostics and the
  classifier's raster reasons came from `build_display_list()` and
  `classify_list(&list.resolved())`.
- Chrome: the same flags `chrome_refs` uses, with `--virtual-time-budget=2000`.
- Animated pages are not comparable frame for frame: Sparklemotion's headless clock stays at t=0 and Chrome
  is about 2 s in. Hover, click and scroll were not exercised; static "simulated state" demos
  stand in for them.
- 75 of the 80 pages use `system-ui`. Because of bug 1 below, the comparison was run twice: as
  written, and with `system-ui`/`-apple-system`/`BlinkMacSystemFont` swapped for Helvetica, so
  the other gaps were not hidden behind missing text.
- Evidence (left Sparklemotion, right Chrome): `/tmp/ak-out/*.sbs.png` (as written) and
  `/tmp/ak-out-h/*.sbs.png` (Helvetica). The extracted pages are in `/tmp/ak-pages*`, the survey
  was run with `cargo run -p sparklemotion_conformance --bin survey`, and the minimal pages are in
  `/tmp/ak-min*`, `/tmp/ak-z`, `/tmp/ak-tr*`, `/tmp/ak-sc`, `/tmp/ak-cp`, `/tmp/ak-b`.

## Part 1: bugs in what Sparklemotion already claims to do (fix these first)

These are not missing features. Each one breaks pages that use only "supported" CSS, and
together they cause most of the visible differences.

### 1. SF Pro text vanishes in every rasterised part

- **Seen in:** any `system-ui` text inside a rounded `overflow: hidden` box, an opacity group,
  a transform or a filter. Cards, the cinematic reveal title, liquid glass, scrollbar-gutter,
  masonry cards, the noise cards, the FAB icon and more.
- **Cause, confirmed:** `ttf-parser` 0.25.1 parses `/System/Library/Fonts/SFNS.ttf` on this
  macOS but returns no outline for its glyphs (`H` gives 0 segments, `bbox=None`; Helvetica gives
  13). `raster/text.rs::glyph_path` then returns `Outlines::Blank`, which means "only spaces",
  so the part draws without its text and nothing reports it.
- **Fixed (2026-12-08):** the rasteriser reads outlines with `skrifa` 0.44 (already linked
  through usvg and blitz-dom), and a glyph it cannot draw refuses the part instead of drawing
  blank. `san_francisco_draws_and_its_weight_axis_is_applied` rasterises SF on macOS. The code-built
  test font's box glyphs now carry a left side bearing that matches their outline, because
  skrifa, like FreeType, moves an outline to its `hmtx` bearing.

### 2. Variable-font axis values are dropped at paint

- **Seen in:** bold `system-ui` paints at regular weight. SF text also looks tightly spaced,
  because Parley lays out at the asked-for instance and GPUI paints the default one.
  `DegradedKind::FontVariationsDropped` already names this.
- **Fixed for `wght` on system families (2026-12-08):** GPUI has no axis API, but macOS lists San
  Francisco's named weights as faces, so `paint/fonts.rs` asks GPUI for the run's `wght` and
  keys its cache per instance. It then checks the pick: the face's advances must change from
  the default weight by the ratio skrifa gives for the run's axis values. Otherwise
  `FontVariationsDropped` is still reported, as it is for Skia and for a document's own variable
  font, which GPUI only knows at its default. `paint_bold_system_ui_draws_the_bold_instance`
  covers it. Other axes (`wdth`, `GRAD`, `font-variation-settings`) are still dropped on the
  native path.
- **Optical size, fixed (2026-12-08).** CoreText, and so Chrome on macOS, sets SF's `opsz` from
  the font size; Sparklemotion laid SF out at the default `opsz` 28, about 4-5% narrower (bold `H` at 20px:
  14.59px against 15.41px). Two causes: Stylo's `layout.variable_fonts.enabled` pref was off, so
  `font-variation-settings` and `font-optical-sizing` were dropped from every page, and Blitz
  never applies `font-optical-sizing`. The engine now sets the pref, and the shim plus a
  user-agent rule apply `opsz` = font size while keeping author axes inheriting (see
  `docs/css-shim.md`, "Optical size"). Wrapped SF paragraphs now break at the same words as
  Chrome. Across the 80 pages, together with bugs 1 and 2, 58 pages moved closer to Chrome and
  the mean pixel difference fell from 9.48% to 8.39%. The two pages that moved away did so
  because of other gaps (`line-clamp`, page-root backdrop). The native painter accepts `opsz`
  equal to the font size on macOS, because CoreText applies it by itself.

### 3. Transitioned transforms are applied twice

- **Seen in:** `translate: 80px` with `transition: translate` lands at +160px.
  `scale: .5` with a transition is off by `(1-s)·size/2` again. `rotate` is shifted the same
  way. Without a transition all three are correct. Pages affected: nudging siblings, odometer
  (shows `8` instead of `45`), floating label, pixel squeeze, layered-shadow "pressed" button
  (its label disappears) and any hover-scale card.
- **Likely location:** the binding path from T14 (`engine/bindings.rs` and
  `engine/keyframe_bindings.rs` → `DisplayList::bind`). The bound transform is applied on top of
  the transform the engine already put on the element, even at rest.
- **Repro:** `/tmp/ak-tr2/t.html`.

### 4. Paint order: hoisted absolute boxes paint over later positioned siblings

- **Seen in:** `<div style="position:absolute">` (blob) followed by
  `<div style="position:relative">` (glass panel), both `z-index: auto`. Sparklemotion puts the blob on
  top; CSS 2 Appendix E step 8 paints them in tree order. Two `relative` siblings are fine.
  Pages: Android blur, and any blob-behind-glass layout.
- **Likely location:** `engine/display_list/walk.rs:173-179`. A box moved to its containing
  block's stacking context (`moved_here`) is appended to `painted`. It should be merged by tree
  order among that context's step-8 boxes.
- **Repro:** `/tmp/ak-z/f-block.html`.

### 5. `mix-blend-mode` with no isolating ancestor collapses its whole part

- **Seen in:** a blend whose nearest group is the page root. That is the usual case,
  `position: relative` without `z-index`. The rasteriser refuses it (T10 decision) and the
  painter's native fallback paints the blended layer as a normal opaque layer. The fallback also
  drops masks, rounded clips and blurs in the same part.
  - Colour picker: a flat tinted block.
  - Holographic foil: a flat gradient with no content.
  - Noise overlay: full-strength noise.
  - Voice orb: a square instead of a circle.
- **Fix options:**
  - Rasterise the blend against the content painted beneath it within its bounds, using a
    bounded "virtual backdrop root". This is the cheapest correct route.
  - Treat the page root as the group for documents that use blends.
  - Wait for GPU readback (T29).

  At minimum, the fallback should keep the part's mask and rounded clip.

### 6. `clip-path: inset()` that collapses to nothing shows everything

- **Seen in:** `inset(50% 0)` (the "closed" state of the cinematic reveal) is an empty
  rectangle. `display_list/clip_path.rs::shape_path` returns `None` for it, which the caller
  treats as "no clip". CSS clips everything away.
- **Fix:** return an empty path, or a "clip all" marker, for degenerate shapes.

### 7. Scroll-driven `transform` with `fill: none` is inactive at progress 0

- **Seen in:** at scroll 0, `animation: fill linear; animation-timeline: scroll()` with
  `scaleX(0)→scaleX(1)` renders untransformed, so progress bars show full at the top of the page.
  `width` and `opacity` animations, and `transform` with `fill: both`, are correct. CSS counts
  the start of the range as active.
- **Repro:** `/tmp/ak-sc/u.html`.

### 8. `repeating-conic-gradient` does not repeat

- **Seen in:** the checkerboard `repeating-conic-gradient(#a 0 25%, #b 0 50%) 0 0 / 34px 34px`
  renders as stripes, one half/half sweep per tile.
- **Likely location:** `raster/shader.rs::conic`, in the spread handling of
  `SweepGradient::new(..., lo*360, hi*360, ..., mode, ...)`.

### 9. Paint losses never reach the host

- **Seen in:** nothing in `adapters/primary/document` calls `Painter::take_report()`, so
  refused rasters, approximations and dropped font variations are invisible to an app.
- **Fix:** drain the report after each paint into `DocumentEvent::Warning`, or a typed event.
  This would have made bugs 1, 2 and 5 obvious.

### 10. Smaller parity issues

- **`button` box-sizing:** `button` and `input[type=button|submit|reset]` lack
  `box-sizing: border-box` in Blitz's UA sheet, so `width: 100%` plus padding overflows (seen in
  color-mix). Chrome's UA also gives buttons a 13.33px font. Add both to the shim's UA `FORMS`
  sheet (`engine/shim.rs:43`).
- **`background-clip: text` fallback misses cases:** fixed 2026-12-09; elements are now
  found from their computed style, inline elements and pseudo-elements included (see Part 2).
- **Scrollbar thumbs at rest:** overlay scrollbar thumbs paint at rest, including spurious
  horizontal ones (carousel, collapsing header, card shine, orb). macOS overlay scrollbars hide
  until scrolled. This overlaps the uncommitted `horizontal_scroll.rs` work.
- **`line-height: normal`:** **Fixed 2026-12-09** for the families that differed. Chrome on
  macOS makes Times, Helvetica and Courier 15% taller than their fonts say (a WebKit quirk), and
  its `monospace` is Menlo where fontique's is Courier. Sparklemotion registers copies of those three
  families with a raised ascender and maps `monospace` to Menlo: every line box of a test page
  (sans, serif, mono, 16 and 24px) now matches Chrome to the pixel (23.0% to 4.4% different;
  the rest is form-control sizing). A font file cannot round per size as Chrome does, so a
  few sizes (not 16px) are 1px short.
- **Data URLs:** Sparklemotion decodes `data:` SVG URLs with an unescaped `#` that Chrome rejects
  (lazy-loading page). It is more lenient than the spec; decide whether that is wanted.

## Part 2: CSS and HTML features that are missing

The "Pages" column counts pages whose effect depends on the feature.

| Feature | Pages | What happens now | What it would take |
| --- | --- | --- | --- |
| Placeholder text | 3+ | **Fixed 2026-12-09.** An empty field's placeholder is laid out with a copy of its editor and painted in Chrome's `#757575`, or the colour of an author `::placeholder` rule (moved onto the field by the shim). `opacity`, `font-style` and `font-weight` are read too, and placeholders find `@font-face` fonts under the rule's family name (WOFF included), through a font collection shared with Blitz | Done |
| SVG styled by document CSS (`fill`, `stroke`, `stroke-dasharray/-dashoffset`, `stroke-width`) | 4 (SVG logos, animated checkbox, squircle dot, button arrows) | **Fixed 2026-12-09.** Stylo does compute these (the earlier note was wrong; only `paint-order` fails to parse). `engine/svg.rs` writes the computed values into each element's `style` where CSS sets them, and copies `url(#id)` and `href="#id"` targets from other `<svg>`s of the page into the drawing | Done |
| `background-clip: text` | 3 | **Fixed 2026-12-09.** The shim keeps it as `--sparklemotion-background-clip: text`; the builder paints the background cut to the element's glyph runs (`ClipShape::Text`), for blocks, inline elements (sliced across lines) and blocks with nested text. The scroll-highlight page now matches Chrome. The `background` shorthand's `text` keyword and per-layer lists (`padding-box, text`) are read | Done |
| `background-clip: border-area` | 1 | Parsed, but painted as `border-box` (`background.rs:41`, `_ => Border`), no diagnostic | Clip the layer to the border ring (rounded border box minus padding box, even-odd), respecting dashes later |
| Dashed and dotted borders | 3 | **Fixed 2026-12-09.** Uniform dashed borders stay on GPUI's native dashed quad. The rasteriser now draws dotted (round dots from 3px, square below), dashed (in mixed borders), double, groove, ridge, inset and outset, each side in its mitred part of the ring, with Chrome's shading (`#888` gives `#343434` and `#dddddd`). A test page of all of them went from 3.1% to 1.0% different from Chrome. GPUI's quad dashes 2 on, 1 off at any width, where Chrome dashes 3 on, 2 off below 3px, so thinner dashed borders are rasterised; dashed sides with square corners are laid out per side as Chrome does, a dash at each end and the gaps fitted. GPUI rounds its dash count down where Chrome takes the nearest, so a dashed border stays native only when the counts agree. Square dots (to 3px) follow Chrome's pixel layout: a dot at each end and gaps one width wide. Rounded corners keep their arcs and dash the whole centre line from the end of the top-left corner, as Blink does. Pages: dashed 1.1% to 0.2%, dotted 4.3% to 1.3%, rounded dashed and dotted 3.7% to 2.5% (sub-pixel offsets along the arcs). Cost, measured with `cargo bench -p sparklemotion --features raster-effects --bench raster` on a 320 by 200 box: a thin dashed or dotted border rasterises in 0.22 to 0.27 ms at 1x and 0.63 to 0.65 ms at 2x (6px round dots 0.38 and 0.87 ms), about 1.4 times the rasteriser's solid ring. The output is cached, so this is paid when the border first paints or changes, not every frame; twenty such boxes appearing at once take about 13 ms at 2x | Done |
| Counters (`counter-reset/increment`, `counter()`) | 1 | Ignored (matrix row, T08), so the animated `@property` counter shows `%` only | Compute counters in tree order during the resolve and substitute `counter()` in generated content |
| `list-style-type` beyond disc/circle/square/decimal/alpha | 2 | Blitz `layout/list.rs::marker_for_style` falls back to `□` (CJK formal and informal) | Generate marker text in Sparklemotion for the CSS Counter Styles predefined set, or patch Blitz upstream |
| Symbol font fallback (✦ ✕ ✓ ⏮ ▶ ⏭ →) | 4 | Wrong or `.notdef`-like glyphs | Check `engine/fonts.rs`'s deterministic `FontContext` fallback chain; it likely lacks system symbol fonts (Apple Symbols, Menlo, Apple Color Emoji). Needs a minimal repro first |
| `-webkit-line-clamp` | 1 | Ignored: all lines show, no ellipsis | After layout, cut the Parley lines at N and shape an ellipsis on the last line. Engine adapter work |
| Multi-column (`column-count`) | 1 (masonry fallback) | Single column | Neither Taffy nor Blitz has multicol; large. Grid masonry falls back in Chrome too, so it is not needed |
| `transform-style: preserve-3d`, `backface-visibility` | 2 | Flattened: the 3D ring shows one card | Known T10 gap: depth-sort the 3D plane set and resample each plane |
| `corner-shape` (`squircle`, `superellipse()`) | 2 | Not parsed by Stylo 0.22; plain radius | Shim to `--sparklemotion-corner-shape`; extend the domain's rounded rect with a corner curve; raster path. The page fallback `clip-path: url(#id)` is also unsupported (`ClipPathSkipped`) |
| `clip-path: url(#svg-clipPath)`, `path()`, `shape()` | 2 | Skipped (diagnostic) | Resolve `url(#id)` against an inline `<svg><clipPath>` with usvg; parse `path()` into `domain::path` |
| `filter: url(#svg-filter)` (`feDisplacementMap`, `feTurbulence`) | 1 | `StyloFilter::Url => None` (`effects.rs:41`), so the filter is dropped | Run the referenced SVG filter through resvg's filter code on the rasterised layer. Large, but resvg already does it |
| Anchor positioning outside the top layer | 1 (gliding pill) | Not positioned (T19 limitation) | Extend `engine/anchors.rs` to normal-flow absolute boxes, with a relayout after the anchor resolves |
| `::selection` colours | 1 | Fixed selection colour (T12 gap) | Read `::selection` computed style for the selected run |
| `contrast-color()` | 1 | Not parsed; the page's `@supports` fallback renders correctly | Optional: shim computes it in Sparklemotion (WCAG contrast against the resolved background) |
| `autofocus` | 1 | Not honoured on load | Focus the first `[autofocus]` control after the first resolve |
| `resize` on textarea | 1 | Value respected, no grip painted; dragging not exercised | Paint the grip; wire a drag to set width/height |
| `image-rendering: pixelated` | 1 | Not implemented (checked by reading the code); no visible difference at 1x | Nearest-neighbour sampling in `paint/images.rs` and the rasteriser when upscaling |
| `<picture>`/`<source>`/`srcset`, AVIF | 2 | Blitz loads only `img[src]`; the `image` crate has no AVIF feature. Pages still render via fallbacks | `srcset` selection by density; AVIF only if wanted (adds a decoder) |
| `backdrop-filter` at the page root | 5 | Approximated (T10 decision): no blur | Same "virtual backdrop root" idea as blend (Part 1, item 5) |
| Multiple `mask` layers | 0 here | First layer only (`MaskLayersDropped`) | Not needed for this set |

Desktop no-ops that need no change: `loading="lazy"`, `fetchpriority`, `dvh`/`svh`/`lvh`
(supported), iOS input zoom.

Seven pages use `<script>`. Each script has a Rust equivalent already, so the work is a fixture
port, not engine work:

- `dialog.showModal()` → T19 modal API.
- `showPopover()` → `show_popover`.
- Range `input` setting a custom property → `on_input` + `set_style_property`.
- `scrollIntoView` → `scroll_to`.
- Confetti creating spans → template patch.
- Programmatic text selection: no public API was found. Check whether one is wanted.

## Part 3: already works (matches Chrome apart from capture time or font)

`:has()` (11 pages, including sibling nudges and the radio-driven colour state), `:focus-within`,
`accent-color`, `caret-color` value, `color-mix()`, `aspect-ratio`, `sibling-index()` stagger,
`steps()` sprites, `@property` typed animation (rotating glow), `@starting-style` and
`allow-discrete` (FAB; frozen at t=0), `animation-timeline: view()`/`scroll()` for non-transform
properties, `prefers-reduced-motion`, `pointer-events: none`, CSS masks (gradient and SVG,
single layer), `text-shadow` neon, layered `box-shadow`, `filter: blur()` glows,
`background: inherit` glow, conic/radial/linear gradients (non-repeating conic), WebP, inline
and data-URL SVG images, `feTurbulence` inside an SVG image, popover + top-layer anchoring
(split button), `dvh`, `@supports` fallbacks (`contrast-color`, masonry) that answer honestly.

## Suggested order

1. Bug 9 (surface paint reports). Bug 1, bug 2's `wght` case and SF's optical size are
   fixed.
2. Bugs 3, 4, 6, 7, 8. Each is local, with a minimal repro ready to become a regression test.
3. The UA parity fixes and placeholder painting. Cheap, and they affect every form.
4. SVG `fill`/`stroke` through the shim, `background-clip: text`/`border-area`, dashed borders.
   These are the icon and gradient-text idioms that recur across the set.
5. Blend and backdrop at the page root (one design for both), and bug 2's remaining axes.
6. Counters and list styles, symbol fallback, line clamp, corner-shape, `url()` clip paths and
   filters, anchors outside the top layer, preserve-3d, multicol, in rough order of value per
   effort.

Turning each page into a fixture under `crates/sparklemotion_conformance/fixtures/chrome/` (as T22 plans
for the three guides) would track all of this. Several pages only match Chrome once a fixed
animation time is set on both sides, so the harness would need a "time" meta for Chrome
(`--virtual-time-budget`) and Sparklemotion (advance the test clock).
