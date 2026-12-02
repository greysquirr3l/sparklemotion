# CSS support matrix (blitz-dom 0.3.0-beta.4)

Which CSS the engine adapter (`crates/ohmy/src/adapters/secondary/engine/`) really applies,
checked against blitz-dom 0.3.0-beta.4 and its Stylo 0.22. The guides in `~/Projects` and the
pattern_lab pages use recent CSS; later tasks must not assume a feature works because it
parses.

The table below is generated. `engine::tests::matrix` probes every row against the real
engine and fails when this file differs from what it observes. After an intended change
(for example a blitz bump), run
`OHMY_BLESS=1 cargo test -p ohmy --features document engine::tests::matrix`, then read the
diff.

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

The `@supports` columns run the engine's own `@supports` evaluator on a condition that names
the feature. An answer is **honest** when it agrees with the status, and a **DEFECT** when the
engine says true for something that is not supported. Stylo answers `@supports` by asking
whether the declaration or selector parses, so any parsed-but-ignored row is a defect: the
guides' progressive-enhancement fallbacks would not run. Blitz cannot be patched from here,
so the task named in each defect must make the fallback run (by implementing the behaviour in
ohmy's own layers, or by rewriting the stylesheet before it reaches the engine) and flip the
row. `@supports` for at-rules has no condition syntax in this Stylo, so those rows show `-`.

## What the engine cannot be given

- **`prefers-reduced-motion`**: the caller's value is stored (`EngineDocument::media`), but
  Stylo's servo media features have no such feature, so neither `reduce` nor `no-preference`
  ever matches. T14 must honour the preference itself (skip or shorten animations) and decide
  how stylesheet rules written against it are handled.
- **`:focus-visible` and `:focus-within`**: the caller's `FocusVisible` and `Focus` states are
  stored on the element, but Blitz's selector matcher answers false for both pseudo-classes
  (`match_non_ts_pseudo_class` in `blitz-dom/src/stylo.rs`). T12 must supply the behaviour.
- **`:placeholder-shown`, `:user-valid`, `:user-invalid`, `:popover-open`**: also hard-coded
  false. T13 and T18 own them.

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
- **`accent-color`, `field-sizing`, `scroll-padding-*`, `scroll-timeline-name`,
  `view-timeline-name`, `timeline-scope`, the `animation-range` shorthand**: gecko-only in
  Stylo 0.22 through 0.25, so the servo build drops them.
- **`:focus-within`, `:focus-visible`, `:placeholder-shown`, `:user-valid`, `:user-invalid`,
  `:popover-open`**: hard-coded to never match in Blitz beta.4. Beta.5 and beta.6 add a real
  `:focus-within` (the `FOCUS_WITHIN` state bit); the other five stay false.
- **Anchor positioning properties**: gecko-only on Stylo 0.22. They parse, without layout, on
  Stylo 0.24 behind a preference.
- **`prefers-reduced-motion`**: Stylo 0.25 adds a servo media feature, but Blitz does not
  expose the `Device`, so the host still cannot reach it.

The `@supports` defects listed under the table are the same gap seen from the stylesheet side:
the engine says true for things it does not do. The css-shim task will own making every
remaining `@supports` answer honest.

## Probes and what they run on

Layout and style probes use an 800 by 600 viewport at scale 1 with a margin reset. Animation
probes use the injected clock (`resolve(now)`), never a real one. Fonts are the system
fonts, so no row depends on text metrics.

## Known differences from Chrome

Outside the generated table, these are known and not being chased:

- The system colour `ButtonFace` resolves to 220 per channel (`#dcdcdc`) in the engine, where
  Chrome gives 239 (`#efefef`). Other system colours were not compared.
- `background-clip: text` is dropped by Stylo's servo build at parse time, so no probe can see it
  in a computed style. The display list builder finds it in `<style>` text and `style`
  attributes and paints no background for those elements (`BackgroundClipTextUnsupported`).
- Only the first `mask-image` layer reaches the display list (`MaskLayersDropped`).
- `writing-mode: vertical-*` and `unicode-bidi: bidi-override` are parsed and ignored: text is
  laid out horizontally and left to right.

## Matrix

<!-- matrix:start -->

Totals: 27 supported, 11 parsed-but-ignored, 15 unsupported, 3 unknown.

| Feature                                           | Status                                                                          | `@supports` probe                             | `@supports` answer           | Gap owner                 | Evidence                                                                                               |
| ------------------------------------------------- | ------------------------------------------------------------------------------- | --------------------------------------------- | ---------------------------- | ------------------------- | ------------------------------------------------------------------------------------------------------ |
| `:has()`                                          | supported                                                                       | `selector(:has(a))`                           | true; honest                 | -                         | `div:has(> .x)` resizes only the div that has the block child, and again when the class is added later |
| `:focus-within`                                   | parsed-but-ignored                                                              | `selector(:focus-within)`                     | true; DEFECT: claims support | T12 (selectors)           | focus set on a child; the parent never matches                                                         |
| `:focus-visible`                                  | parsed-but-ignored                                                              | `selector(:focus-visible)`                    | true; DEFECT: claims support | T12 (selectors)           | focus and focus-visible set on a button; it never matches                                              |
| `:placeholder-shown`                              | parsed-but-ignored                                                              | `selector(:placeholder-shown)`                | true; DEFECT: claims support | T13 (form pseudo-classes) | an empty input with a placeholder never matches                                                        |
| `:user-invalid`                                   | parsed-but-ignored                                                              | `selector(:user-invalid)`                     | true; DEFECT: claims support | T13 (form pseudo-classes) | a required empty input under every caller-supplied state never matches                                 |
| `:user-valid`                                     | parsed-but-ignored                                                              | `selector(:user-valid)`                       | true; DEFECT: claims support | T13 (form pseudo-classes) | a valid input under every caller-supplied state never matches                                          |
| `:popover-open`                                   | parsed-but-ignored                                                              | `selector(:popover-open)`                     | true; DEFECT: claims support | T18 (popover)             | a popover element with `open` and every state set never matches                                        |
| `translate`                                       | supported                                                                       | `(translate: 10px 20px)`                      | true; honest                 | -                         | resolved element transform                                                                             |
| `scale`                                           | supported                                                                       | `(scale: 2)`                                  | true; honest                 | -                         | resolved element transform                                                                             |
| `rotate`                                          | supported                                                                       | `(rotate: 90deg)`                             | true; honest                 | -                         | resolved element transform                                                                             |
| `inset`                                           | supported                                                                       | `(inset: 10px 20px)`                          | true; honest                 | -                         | absolute box lands at 20,10 and fills the rest                                                         |
| `color-mix(in srgb, ...)`                         | supported                                                                       | `(color: color-mix(in srgb, red, blue))`      | true; honest                 | -                         | computed colour differs from the default                                                               |
| `rgb(r g b / a)`                                  | supported                                                                       | `(color: rgb(10 20 30 / 0.5))`                | true; honest                 | -                         | computed colour differs from the default                                                               |
| `oklch()`                                         | supported                                                                       | `(color: oklch(0.7 0.1 200))`                 | true; honest                 | -                         | computed colour differs from the default                                                               |
| `oklab()`                                         | supported                                                                       | `(color: oklab(0.7 0.1 0.1))`                 | true; honest                 | -                         | computed colour differs from the default                                                               |
| `dvh` unit                                        | supported                                                                       | `(height: 50dvh)`                             | true; honest                 | -                         | `50dvh` is 300 in a 600 high viewport                                                                  |
| `lh` unit                                         | supported                                                                       | `(height: 2lh)`                               | true; honest                 | -                         | `2lh` is 40 with a 20px line height                                                                    |
| `position: sticky`                                | parsed-but-ignored                                                              | `(position: sticky)`                          | true; DEFECT: claims support | T12 (scroll state)        | viewport scrolled 100px; the sticky header stays at the top                                            |
| `scroll-padding-top`                              | unsupported                                                                     | `(scroll-padding-top: 10px)`                  | false; honest                | T12 (scroll state)        | computed value reaches the style; scrolling itself is not exercised                                    |
| `caret-color`                                     | supported                                                                       | `(caret-color: red)`                          | true; honest                 | -                         | computed value reaches the style; the caret is painted by T13                                          |
| `accent-color`                                    | unsupported                                                                     | `(accent-color: red)`                         | false; honest                | T13 (form controls)       | computed value reaches the style                                                                       |
| `field-sizing: content`                           | unsupported                                                                     | `(field-sizing: content)`                     | false; honest                | T13 (form controls)       | an input with `field-sizing: content` is narrower than the fixed default                               |
| `scroll-timeline-name`                            | unsupported                                                                     | `(scroll-timeline-name: --s)`                 | false; honest                | T14 (animations)          | declaration parse only                                                                                 |
| `animation-timeline`                              | parsed-but-ignored                                                              | `(animation-timeline: scroll())`              | true; DEFECT: claims support | T14 (animations)          | animation with `scroll()` is not time-driven (opacity at 0.5s is not 0.5)                              |
| `animation-range`                                 | unsupported                                                                     | `(animation-range: entry 0% exit 100%)`       | false; honest                | T14 (animations)          | declaration parse only                                                                                 |
| view() timeline                                   | parsed-but-ignored                                                              | `(animation-timeline: view())`                | true; DEFECT: claims support | T14 (animations)          | animation with `view()` is not time-driven (opacity at 0.5s is not 0.5)                                |
| view() named ranges (entry, cover, contain, exit) | unsupported                                                                     | `(animation-range: contain 0% cover 50%)`     | false; honest                | T14 (animations)          | declaration parse only                                                                                 |
| `timeline-scope`                                  | unsupported                                                                     | `(timeline-scope: --s)`                       | false; honest                | T14 (animations)          | declaration parse only                                                                                 |
| `anchor-name`                                     | unsupported                                                                     | `(anchor-name: --a)`                          | false; honest                | T18 (anchor positioning)  | declaration parse only                                                                                 |
| `position-anchor`                                 | unsupported                                                                     | `(position-anchor: --a)`                      | false; honest                | T18 (anchor positioning)  | declaration parse only                                                                                 |
| `anchor()`                                        | unsupported                                                                     | `(top: anchor(bottom))`                       | false; honest                | T18 (anchor positioning)  | box with `top: anchor(bottom)` lands under its anchor at 50,60                                         |
| `anchor-size()`                                   | unsupported                                                                     | `(width: anchor-size(width))`                 | false; honest                | T18 (anchor positioning)  | box with `width: anchor-size(width)` is as wide as its 100px anchor                                    |
| `transition-behavior: allow-discrete`             | supported                                                                       | `(transition-behavior: allow-discrete)`       | true; honest                 | -                         | `visibility` stays visible 0.3s into a transition to hidden                                            |
| `overlay` transition                              | unknown (needs the T14 animation driver to observe a run)                       | `(transition: overlay 1s allow-discrete)`     | true; unverified             | T14 (animations)          | parses; running it needs the animation driver                                                          |
| `display` transition                              | unknown (needs the T14 animation driver to observe a run)                       | `(transition: display 1s allow-discrete)`     | true; unverified             | T14 (animations)          | parses; running it needs the animation driver                                                          |
| `sibling-index()`                                 | supported                                                                       | `(width: calc(sibling-index() * 10px))`       | true; honest                 | -                         | third child is 30px wide                                                                               |
| `sibling-count()`                                 | supported                                                                       | `(width: calc(sibling-count() * 10px))`       | true; honest                 | -                         | three children give 30px                                                                               |
| `clip-path: polygon()`                            | supported                                                                       | `(clip-path: polygon(0 0, 100% 0, 50% 100%))` | true; honest                 | -                         | computed value reaches the style; painting is T08/T10                                                  |
| `perspective` with `preserve-3d`                  | supported                                                                       | `(transform-style: preserve-3d)`              | true; honest                 | -                         | both computed values reach the style; 3D painting is T10                                               |
| `text-shadow`                                     | supported                                                                       | `(text-shadow: 1px 1px red)`                  | true; honest                 | -                         | computed value reaches the style                                                                       |
| `backdrop-filter`                                 | supported                                                                       | `(backdrop-filter: blur(4px))`                | true; honest                 | -                         | computed value reaches the style                                                                       |
| `filter`                                          | supported                                                                       | `(filter: blur(2px))`                         | true; honest                 | -                         | computed value reaches the style                                                                       |
| CSS counters                                      | parsed-but-ignored                                                              | `(counter-increment: c)`                      | true; DEFECT: claims support | T08                       | `counter(c)` in `::before` gives the span a width                                                      |
| `aspect-ratio`                                    | supported                                                                       | `(aspect-ratio: 2 / 1)`                       | true; honest                 | -                         | 100px wide at 2/1 is 50px high                                                                         |
| `text-wrap`                                       | unsupported                                                                     | `(text-wrap: balance)`                        | false; honest                | T08                       | computed value reaches the style; balancing is not measured                                            |
| `::before` and `::after` generated content        | supported                                                                       | `selector(::before)`                          | true; honest                 | -                         | `content: "abc"` gives an empty span a width                                                           |
| `attr()`                                          | supported                                                                       | `(content: attr(data-x))`                     | true; honest                 | -                         | `content: attr(data-x)` gives the span a width                                                         |
| `clamp()`/`min()`/`max()`/`calc()` with units     | supported                                                                       | `(width: clamp(10px, 50vw, 300px))`           | true; honest                 | -                         | four widths resolve to 300, 100, 100 and 180                                                           |
| `<video>` with a poster                           | unknown (only the box size is observable; poster painting is a T08/T09 concern) | -                                             | n/a                          | T08                       | a 100x50 box is laid out; the poster image is not observable through the API                           |
| CSS nesting                                       | supported                                                                       | `selector(&)`                                 | true; honest                 | -                         | `&.n` nested in `#t` raises the box                                                                    |
| `@starting-style`                                 | unsupported                                                                     | -                                             | n/a                          | T14 (animations)          | opacity transitions from the starting value, half way at 0.5s                                          |
| nested `@starting-style`                          | unsupported                                                                     | -                                             | n/a                          | T14 (animations)          | same, with the rule nested inside `#t`                                                                 |
| `@supports` rule                                  | supported                                                                       | `(display: flex)`                             | true; honest                 | -                         | a true condition applies, a false one and `not` of it behave                                           |
| `@media (prefers-reduced-motion)`                 | parsed-but-ignored                                                              | -                                             | n/a                          | T14 (animations)          | caller sets `reduce`; neither `reduce` nor `no-preference` ever matches                                |
| `@property`                                       | supported                                                                       | -                                             | n/a                          | -                         | an unset typed property takes its registered initial value                                             |
| `@container` with `container-type`                | unsupported                                                                     | -                                             | n/a                          | T08                       | a child restyles when its 300px container passes `min-width: 200px`                                    |

### `@supports` defects

- `:focus-within` is parsed-but-ignored but `@supports selector(:focus-within)` is true. Fix: T12 (selectors).
- `:focus-visible` is parsed-but-ignored but `@supports selector(:focus-visible)` is true. Fix: T12 (selectors).
- `:placeholder-shown` is parsed-but-ignored but `@supports selector(:placeholder-shown)` is true. Fix: T13 (form pseudo-classes).
- `:user-invalid` is parsed-but-ignored but `@supports selector(:user-invalid)` is true. Fix: T13 (form pseudo-classes).
- `:user-valid` is parsed-but-ignored but `@supports selector(:user-valid)` is true. Fix: T13 (form pseudo-classes).
- `:popover-open` is parsed-but-ignored but `@supports selector(:popover-open)` is true. Fix: T18 (popover).
- `position: sticky` is parsed-but-ignored but `@supports (position: sticky)` is true. Fix: T12 (scroll state).
- `animation-timeline` is parsed-but-ignored but `@supports (animation-timeline: scroll())` is true. Fix: T14 (animations).
- view() timeline is parsed-but-ignored but `@supports (animation-timeline: view())` is true. Fix: T14 (animations).
- CSS counters is parsed-but-ignored but `@supports (counter-increment: c)` is true. Fix: T08.
<!-- matrix:end -->

## SVG: unsupported, on purpose

The engine adapter builds blitz-dom without its `svg` feature. An `<img>` whose bytes are
SVG, a CSS `url()` that points at one, and an inline `<svg>` element draw nothing: the image
is reported once as `LoadError::Undecodable { what: "image" }` and keeps an empty box of the
size given by `width` and `height`. Nothing in the matrix above is probed through SVG.

The reason is security, not missing work. With the feature on, Blitz parses SVG with
`usvg::Options::default()`, whose `<image href>` resolver calls `Path::exists` and
`std::fs::read` on any path with no allowlist. A document could read a local image into its
own rendering, and a FIFO as the path hangs the load. Blitz exposes no way to replace that
resolver, and a scan of the SVG text cannot prove an inline `<svg>` safe, so the feature is
off (see `docs/security.md`, "SVG").

The hook that would allow turning it back on is an `ImageHrefResolver` passed through
`usvg::Options`, which blitz-dom beta.4 does not offer. The cost today: no SVG icons or
illustrations in documents. The pattern_lab pages hold no `<svg` and no `.svg` reference, so
they are unaffected. Re-enable it only with a resolver that serves `data:` hrefs and refuses
everything else, and with the FIFO tests in `engine/tests/hardening/svg.rs` as the check.
