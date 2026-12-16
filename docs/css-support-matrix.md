# CSS support matrix (blitz-dom 0.3.0-beta.4)

Which CSS the engine adapter (`crates/sparklemotion/src/adapters/secondary/engine/`) really applies,
checked against blitz-dom 0.3.0-beta.4 and its Stylo 0.22. The guides in
`crates/sparklemotion_conformance/fixtures/recipes/` and the pattern_lab pages use recent CSS;
later tasks must not assume a feature works because it parses.

The table below is generated. `engine::tests::matrix` probes every row twice against the real
engine, once with the engine alone (`EngineOptions::raw_css`) and once with the CSS shim in
front of it (the default, see `docs/css-shim.md`), and fails when this file differs from what
it observes. After an intended change (for example a blitz bump), run
`SPARKLEMOTION_BLESS=1 cargo test -p sparklemotion --features document engine::tests::matrix`, then read the
diff. The same test fails when any answer with the shim claims support that Sparklemotion lacks.

## How a status is decided

- **unsupported**: the parser dropped the declaration, rule, or selector. Checked with the
  engine's own declaration check, selector parse, or by asking the CSSOM whether the rule
  survived.
- **parsed-but-ignored**: it parsed, but the behaviour was looked for and did not happen:
  a box that stayed the same size, a selector that never matched, an animation that stayed
  time-driven.
- **supported**: it parsed and the behaviour was observed through box sizes, resolved
  transforms, or computed values. For paint-only properties (`filter`, `text-shadow`,
  `clip-path`, `caret-color`) the observation is that the value reaches the computed style;
  whether and how it is painted belongs to T08 to T10.
- **unknown**: the public API cannot answer, and the row says why. No status is guessed.

The `@supports` columns evaluate a condition that names the feature, once with the engine's
own evaluator and once through the shim (`EngineDocument::supports`). An answer is **honest**
when it agrees with the status, and a **DEFECT** when it says true for something that is not
supported. Stylo answers `@supports` by asking whether the declaration or selector parses, so
on its own every parsed-but-ignored row is a defect: the guides' progressive-enhancement
fallbacks would not run. The shim answers those features from its capability table, so with
the shim there are no defects. When the task named in a row implements the behaviour, it flips
the capability and the row. `@supports` for at-rules has no condition syntax in this Stylo,
so those rows show `-`.

With the shim, an at-rule the shim takes out (`@starting-style`, `@container`) counts as
parsed: it reaches Sparklemotion in `css_extracted_rules`, but nothing applies it yet.

## What the engine cannot be given, and what the shim does instead

- **`prefers-reduced-motion`**: Stylo's servo media features have no such feature, so on its
  own neither `reduce` nor `no-preference` ever matches. The shim answers `@media` leaves on
  it (and on `prefers-color-scheme` and `hover`) from the caller's `MediaFeatures`, and
  re-runs when they change. T14 still has to honour the preference for animations it drives.
- **`:focus-visible` and `:focus-within`**: Blitz's selector matcher answers false for both
  (`match_non_ts_pseudo_class` in `blitz-dom/src/stylo.rs`). The shim rewrites them to
  `[data-sparklemotion-focus-visible]` and `[data-sparklemotion-focus-within]`, and `set_state` mirrors
  `FocusVisible` and `Focus` into those attributes, so both work.
- **`:placeholder-shown`, `:user-valid`, `:user-invalid`, `:popover-open`**: also hard-coded
  false. The shim rewrites them to mirror attributes, which the form controls (T13) and the top
  layer (T19) set.
- **`:popover-open`, `:open`, `::backdrop` and anchor positioning in a window**: the matrix
  probes the engine with its default capability table, a bare `popover` attribute and a box
  in normal flow, so those rows stay unsupported there. `HtmlDocument::capabilities()` turns
  `PopoverOpen`, `Open`, `AnchorPositioning` and `AppRegion` on, because the view drives the
  top layer: popovers opened by `popovertarget` or `show_popover`, modal dialogs with a
  `<sparklemotion-backdrop>` sibling for `::backdrop`, and `anchor()` / `anchor-size()` resolved for
  top-layer elements after layout (see `docs/architecture.md`, "Window integration"). In a
  window, `@supports selector(:popover-open)`, `selector(:open)`, `(anchor-name: --a)` and
  `(top: anchor(bottom))` are true. Anchoring an element outside the top layer,
  `position-area` and `position-try` are not supported.

## Why each gap exists

These come from the evaluator's reading of the Blitz and Stylo sources, not from a run by the
engine adapter's author, unless a line says it was re-tested. The `Gap owner` column in the
table names the task that carries each one.

- **`:has()`** (fixed): a Stylo preference, `layout.css.has-selector.enabled`, that is off by
  default, so the parser dropped every rule using it. The engine now turns it on once per
  process before the first document is created (`engine/prefs.rs`, through
  `stylo_static_prefs::set_pref!`), and the row is supported with a layout test and a dynamic
  test (adding the class later restyles). `@supports selector(:has(*))` is now true, and
  honestly so.
- **`@container`**: Blitz's `query_container_size` is a FIXME stub in beta.4, beta.5, and
  beta.6, so container queries cannot work through the engine whatever Stylo parses.
- **`@starting-style`**: it parses once a preference is set, but Stylo only resolves the
  starting style under its `gecko` feature, so in the servo build it has no effect.
- **`accent-color`, `field-sizing`, `scroll-padding-*`, `scroll-snap-*`,
  `scroll-timeline-name`, `view-timeline-name`, `timeline-scope`, the `animation-range`
  shorthand**: gecko-only in Stylo 0.22 through 0.25, so the servo build drops them.
- **`:focus-within`, `:focus-visible`, `:placeholder-shown`, `:user-valid`, `:user-invalid`,
  `:popover-open`**: hard-coded to never match in Blitz beta.4. Beta.5 and beta.6 add a real
  `:focus-within` (the `FOCUS_WITHIN` state bit); the other five stay false.
- **Anchor positioning properties**: gecko-only on Stylo 0.22. They parse, without layout, on
  Stylo 0.24 behind a preference.
- **`prefers-reduced-motion`**: Stylo 0.25 adds a servo media feature, but Blitz does not
  expose the `Device`, so the host still cannot reach it.

The `@supports` defects of the engine alone, listed under the table, are the same gap seen
from the stylesheet side: the engine says true for things it does not do. The CSS shim (T17)
answers each of them truthfully; `engine::tests::matrix` pins each one with the task that
flips it.

## Probes and what they run on

Layout and style probes use an 800 by 600 viewport at scale 1 with a margin reset. Animation
probes use the injected clock (`resolve(now)`), never a real one. Fonts are the system
fonts, so no row depends on text metrics.

## Known differences from Chrome

Outside the generated table, these are known and not being chased:

- The system colour `ButtonFace` resolves to 220 per channel (`#dcdcdc`) in the engine, where
  Chrome gives 239 (`#efefef`). Other system colours were not compared.
- `background-clip: text` is dropped by Stylo's servo build at parse time. The CSS shim moves it
  to `--sparklemotion-background-clip: text`, and the display list builder paints those backgrounds cut to
  the element's glyphs (`ClipShape::Text`, drawn by the rasteriser; without one the painter
  paints the glyphs in the background's colour). Blocks, inline elements (sliced across lines as
  Chrome does) and blocks whose text sits in nested blocks all work. The `background`
  shorthand with `text` and per-layer lists (`padding-box, text`) are read, and a later
  `background` or `background-clip` turns the clip off from any stylesheet or `style` attribute.
- Only the first `mask-image` layer reaches the display list (`MaskLayersDropped`).
- `writing-mode: vertical-*` and `unicode-bidi: bidi-override` are parsed and ignored: text is
  laid out horizontally and left to right.
- `unicode-bidi: plaintext` gives the paragraph the direction of its first strong character,
  where Chrome gives every line its own direction: a line that starts with a right-to-left
  character stays at the left of the line box instead of moving to the right. The
  web-platform-tests fixture `wpt/css/css-text/bidi/bidi-lines-001.html` is the case.

## Matrix

<!-- matrix:start -->
Totals with the shim: 49 supported, 4 parsed-but-ignored, 6 unsupported, 2 unknown.

Totals for the engine alone: 28 supported, 13 parsed-but-ignored, 18 unsupported, 2 unknown.

| Feature | Engine | With the shim | `@supports` probe | Engine answer | Answer with the shim | Gap owner | Evidence |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `:has()` | supported | supported | `selector(:has(a))` | true; honest | true; honest | - | `div:has(> .x)` resizes only the div that has the block child, and again when the class is added later |
| `:focus-within` | parsed-but-ignored | supported | `selector(:focus-within)` | true; DEFECT: claims support | true; honest | - | focus set on a child; the parent matches only through the shim's `data-sparklemotion-focus-within` mirror |
| `:focus-visible` | parsed-but-ignored | supported | `selector(:focus-visible)` | true; DEFECT: claims support | true; honest | - | focus and focus-visible set on a button; it matches only through the shim's `data-sparklemotion-focus-visible` mirror |
| `:placeholder-shown` | parsed-but-ignored | supported | `selector(:placeholder-shown)` | true; DEFECT: claims support | true; honest | - | an empty input with a placeholder matches through the shim's `data-sparklemotion-placeholder-shown` mirror, and stops once it has a value |
| `:user-invalid` | parsed-but-ignored | supported | `selector(:user-invalid)` | true; DEFECT: claims support | true; honest | - | a required empty input matches through the shim's `data-sparklemotion-user-invalid` mirror only after the user interacted with it |
| `:user-valid` | parsed-but-ignored | supported | `selector(:user-valid)` | true; DEFECT: claims support | true; honest | - | a valid input matches through the shim's `data-sparklemotion-user-valid` mirror only after the user interacted with it |
| `:popover-open` | parsed-but-ignored | parsed-but-ignored | `selector(:popover-open)` | true; DEFECT: claims support | false; honest | T19 (popover) | a popover element with `open` and every state set never matches |
| `translate` | supported | supported | `(translate: 10px 20px)` | true; honest | true; honest | - | resolved element transform |
| `scale` | supported | supported | `(scale: 2)` | true; honest | true; honest | - | resolved element transform |
| `rotate` | supported | supported | `(rotate: 90deg)` | true; honest | true; honest | - | resolved element transform |
| `inset` | supported | supported | `(inset: 10px 20px)` | true; honest | true; honest | - | absolute box lands at 20,10 and fills the rest |
| `color-mix(in srgb, ...)` | supported | supported | `(color: color-mix(in srgb, red, blue))` | true; honest | true; honest | - | computed colour differs from the default |
| `rgb(r g b / a)` | supported | supported | `(color: rgb(10 20 30 / 0.5))` | true; honest | true; honest | - | computed colour differs from the default |
| `oklch()` | supported | supported | `(color: oklch(0.7 0.1 200))` | true; honest | true; honest | - | computed colour differs from the default |
| `oklab()` | supported | supported | `(color: oklab(0.7 0.1 0.1))` | true; honest | true; honest | - | computed colour differs from the default |
| `dvh` unit | supported | supported | `(height: 50dvh)` | true; honest | true; honest | - | `50dvh` is 300 in a 600 high viewport |
| `lh` unit | supported | supported | `(height: 2lh)` | true; honest | true; honest | - | `2lh` is 40 with a 20px line height |
| `position: sticky` | parsed-but-ignored | parsed-but-ignored | `(position: sticky)` | true; DEFECT: claims support | false; honest | T12 (scroll state) | viewport scrolled 100px; the sticky header stays at the top |
| `scroll-padding-top` | unsupported | unsupported | `(scroll-padding-top: 10px)` | false; honest | false; honest | T12 (scroll state) | computed value reaches the style; scrolling itself is not exercised |
| `caret-color` | supported | supported | `(caret-color: red)` | true; honest | true; honest | - | computed value reaches the style; the caret is painted by T13 |
| `accent-color` | unsupported | supported | `(accent-color: red)` | false; honest | true; honest | - | the engine drops the declaration; the shim moves it to `--sparklemotion-accent-color`, whose computed colour the display list paints check boxes, radio buttons and range sliders with |
| `field-sizing: content` | unsupported | supported | `(field-sizing: content)` | false; honest | true; honest | - | a five-line textarea with `field-sizing: content` grows past its default two rows; the shim moves the declaration to `--sparklemotion-field-sizing` and the engine sizes the field on resolve |
| `scroll-timeline-name` | unsupported | supported | `(scroll-timeline-name: --s)` | false; honest | true; honest | - | a named scroll timeline is half way at half the scroll range |
| `animation-timeline` | parsed-but-ignored | supported | `(animation-timeline: scroll())` | true; DEFECT: claims support | true; honest | - | `scroll()` follows the nearest scroller, and a duration does not put it on the clock |
| `animation-range` | unsupported | supported | `(animation-range: entry 0% exit 100%)` | false; honest | true; honest | - | `0 100px` is half way at 50px of scroll |
| view() timeline | parsed-but-ignored | supported | `(animation-timeline: view())` | true; DEFECT: claims support | true; honest | - | half way through its cover range as the subject crosses the scrollport |
| view() named ranges (entry, cover, contain, exit) | unsupported | supported | `(animation-range: contain 0% cover 50%)` | false; honest | true; honest | - | `contain 0% contain 100%` is half way in the middle of the contain range |
| `timeline-scope` | unsupported | supported | `(timeline-scope: --s)` | false; honest | true; honest | - | an element outside the scroller reads a view timeline hoisted to `body` |
| `anchor-name` | unsupported | unsupported | `(anchor-name: --a)` | false; honest | false; honest | T19 (anchor positioning) | declaration parse only |
| `position-anchor` | unsupported | unsupported | `(position-anchor: --a)` | false; honest | false; honest | T19 (anchor positioning) | declaration parse only |
| `anchor()` | unsupported | unsupported | `(top: anchor(bottom))` | false; honest | false; honest | T19 (anchor positioning) | box with `top: anchor(bottom)` lands under its anchor at 50,60 |
| `anchor-size()` | unsupported | unsupported | `(width: anchor-size(width))` | false; honest | false; honest | T19 (anchor positioning) | box with `width: anchor-size(width)` is as wide as its 100px anchor |
| `transition-behavior: allow-discrete` | supported | supported | `(transition-behavior: allow-discrete)` | true; honest | true; honest | - | `visibility` stays visible 0.3s into a transition to hidden |
| `overlay` transition | unknown (there is no top layer to leave yet) | unknown (there is no top layer to leave yet) | `(transition: overlay 1s allow-discrete)` | true; unverified | true; unverified | T19 (window-integration) | parses; `overlay` only matters with a top layer, which T19 adds |
| `display` transition | parsed-but-ignored | supported | `(transition: display 1s allow-discrete)` | true; DEFECT: claims support | true; honest | - | a closing element stays `display: block` 0.3s into a 1s `allow-discrete` transition |
| `sibling-index()` | supported | supported | `(width: calc(sibling-index() * 10px))` | true; honest | true; honest | - | third child is 30px wide |
| `sibling-count()` | supported | supported | `(width: calc(sibling-count() * 10px))` | true; honest | true; honest | - | three children give 30px |
| `clip-path: polygon()` | supported | supported | `(clip-path: polygon(0 0, 100% 0, 50% 100%))` | true; honest | true; honest | - | computed value reaches the style; painting is T08/T10 |
| `perspective` with `preserve-3d` | supported | supported | `(transform-style: preserve-3d)` | true; honest | true; honest | - | both computed values reach the style; 3D painting is T10 |
| `text-shadow` | supported | supported | `(text-shadow: 1px 1px red)` | true; honest | true; honest | - | computed value reaches the style |
| `backdrop-filter` | supported | supported | `(backdrop-filter: blur(4px))` | true; honest | true; honest | - | computed value reaches the style |
| `filter` | supported | supported | `(filter: blur(2px))` | true; honest | true; honest | - | computed value reaches the style |
| CSS counters | parsed-but-ignored | parsed-but-ignored | `(counter-increment: c)` | true; DEFECT: claims support | false; honest | T08 | `counter(c)` in `::before` gives the span a width |
| `aspect-ratio` | supported | supported | `(aspect-ratio: 2 / 1)` | true; honest | true; honest | - | 100px wide at 2/1 is 50px high |
| `font-variation-settings` | supported | supported | `(font-variation-settings: "wght" 700)` | true; honest | true; honest | - | the computed `font-variation-settings` carries the axis (with the shim, after the automatic `opsz`) |
| `font-optical-sizing` | parsed-but-ignored | supported | `(font-optical-sizing: none)` | true; DEFECT: claims support | true; honest | - | `none` takes the automatic `opsz` out of the computed `font-variation-settings`; the engine alone parses it and never applies it |
| `text-wrap` | unsupported | unsupported | `(text-wrap: balance)` | false; honest | false; honest | T08 | computed value reaches the style; balancing is not measured |
| `::before` and `::after` generated content | supported | supported | `selector(::before)` | true; honest | true; honest | - | `content: "abc"` gives an empty span a width |
| `attr()` | supported | supported | `(content: attr(data-x))` | true; honest | true; honest | - | `content: attr(data-x)` gives the span a width |
| `clamp()`/`min()`/`max()`/`calc()` with units | supported | supported | `(width: clamp(10px, 50vw, 300px))` | true; honest | true; honest | - | four widths resolve to 300, 100, 100 and 180 |
| `<video>` with a poster | unknown (only the box size is observable; poster painting is a T08/T09 concern) | unknown (only the box size is observable; poster painting is a T08/T09 concern) | - | n/a | n/a | T08 | a 100x50 box is laid out; the poster image is not observable through the API |
| `scroll-snap-type` | unsupported | supported | `(scroll-snap-type: y mandatory)` | false; honest | true; honest | - | the engine drops the declaration; the shim moves it to `--sparklemotion-scroll-snap-type`, which the display list builder reads to collect the snap areas of the container |
| `scroll-snap-align` | unsupported | supported | `(scroll-snap-align: center)` | false; honest | true; honest | - | the shim moves the declaration to `--sparklemotion-scroll-snap-align`, which says how each area sits in the snapport |
| `scroll-snap-stop: always` | unsupported | supported | `(scroll-snap-stop: always)` | false; honest | true; honest | - | the shim moves the declaration to `--sparklemotion-scroll-snap-stop`, which stops a scroll at the area it names |
| CSS nesting | supported | supported | `selector(&)` | true; honest | true; honest | - | `&.n` nested in `#t` raises the box |
| `@starting-style` | unsupported | supported | - | n/a | n/a | - | opacity transitions from the starting value, half way at 0.5s |
| nested `@starting-style` | unsupported | supported | - | n/a | n/a | - | same, with the rule nested inside `#t` |
| `@supports` rule | supported | supported | `(display: flex)` | true; honest | true; honest | - | a true condition applies, a false one and `not` of it behave |
| `@media (prefers-reduced-motion)` | parsed-but-ignored | supported | - | n/a | n/a | - | caller sets `reduce`; the engine never matches either value, the shim answers both from the caller |
| `@property` | supported | supported | - | n/a | n/a | - | an unset typed property takes its registered initial value |
| `@container` with `container-type` | unsupported | parsed-but-ignored | - | n/a | n/a | T08 | a child restyles when its 300px container passes `min-width: 200px` |

### `@supports` defects with the shim

None.

### `@supports` defects of the engine alone

- `:focus-within` is parsed-but-ignored but `@supports selector(:focus-within)` is true. Fix: T17 (css-shim).
- `:focus-visible` is parsed-but-ignored but `@supports selector(:focus-visible)` is true. Fix: T17 (css-shim).
- `:placeholder-shown` is parsed-but-ignored but `@supports selector(:placeholder-shown)` is true. Fix: T13 (document-forms).
- `:user-invalid` is parsed-but-ignored but `@supports selector(:user-invalid)` is true. Fix: T13 (document-forms).
- `:user-valid` is parsed-but-ignored but `@supports selector(:user-valid)` is true. Fix: T13 (document-forms).
- `:popover-open` is parsed-but-ignored but `@supports selector(:popover-open)` is true. Fix: T19 (popover).
- `position: sticky` is parsed-but-ignored but `@supports (position: sticky)` is true. Fix: T12 (scroll state).
- `animation-timeline` is parsed-but-ignored but `@supports (animation-timeline: scroll())` is true. Fix: T14 (animations).
- view() timeline is parsed-but-ignored but `@supports (animation-timeline: view())` is true. Fix: T14 (animations).
- `display` transition is parsed-but-ignored but `@supports (transition: display 1s allow-discrete)` is true. Fix: T14 (animations).
- CSS counters is parsed-but-ignored but `@supports (counter-increment: c)` is true. Fix: T08.
- `font-optical-sizing` is parsed-but-ignored but `@supports (font-optical-sizing: none)` is true. Fix: css-parity (variable fonts).
<!-- matrix:end -->

## SVG: drawn by Sparklemotion

Inline `<svg>`, an `<img>` whose bytes are SVG (or gzipped SVG), and a CSS `url()` to one are
drawn. Blitz's own SVG support stays compiled out, because it parses with
`usvg::Options::default()`, whose `<image href>` resolver reads any local path. Sparklemotion parses
and draws SVG with usvg and resvg itself, with options whose resolver reads no file and takes
only raster `data:` images (see `docs/security.md`, "SVG"). Nothing in the matrix above is
probed through SVG.

- Inline `<svg>`: laid out like an image of its intrinsic size (`width`/`height`, else the
  `viewBox`, else 300 by 150), sized by CSS like any replaced element, and drawn at its laid-out
  size and the device scale. `currentColor` takes each element's computed `color`. `<style>`
  inside the SVG applies, and so does document CSS for the paint properties (`fill`, `stroke`,
  `stroke-width`, `fill-opacity`, `stroke-opacity`, `stroke-linecap`, `stroke-linejoin`,
  `stroke-dasharray`, `stroke-dashoffset`, `fill-rule`, `stroke-miterlimit`): Stylo computes
  them, and the drawing gets them in each element's `style`, on the `<svg>` where they differ
  from the initial value and below it where they differ from the parent's. So a rule that
  selects an element beats its presentation attribute, and an inherited value does not. A
  `url(#id)` paint or `href="#id"` that points at another `<svg>` of the page (a shared
  `<defs>`, a sprite sheet) has the element copied into the drawing. `paint-order` does not
  parse in this Stylo.
- Fetched SVG: drawn once at its intrinsic size and handed to Blitz as a PNG, so it is not
  redrawn at the device scale.
- `<image href>` takes PNG, JPEG, GIF and WebP `data:` URLs only; nested SVG, paths and other
  URLs draw nothing. DTDs are refused.
