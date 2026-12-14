# The CSS guides in ohmy

The three modern-CSS guides in `~/Projects` (collapsing header, floating-label input, split
button), copied into `crates/ohmy_conformance/fixtures/recipes/` as they are written, rendered
by ohmy and compared with headless Chrome in the same state.

This is the honest report: what matches Chrome, what differs, and why.

## What is compared

Each guide is a page in `fixtures/recipes/`. A page declares the state it is compared in with
a meta tag of its own:

| Page | State | What the reader has done |
| --- | --- | --- |
| `collapsing-header.html` | `scroll:.scroller=0` | nothing |
| `collapsing-header-scroll-50.html` | `scroll:.scroller=50` | scrolled half the range |
| `collapsing-header-scroll-100.html` | `scroll:.scroller=100` | scrolled the whole range |
| `collapsing-header-scroll-200.html` | `scroll:.scroller=200` | scrolled past it |
| `floating-label-input.html` | none | nothing |
| `floating-label-input-focused.html` | `focus:#username` | clicked into the field |
| `floating-label-input-filled.html` | `type:#username=nick` | typed in the field |
| `floating-label-input-controls.html` | none | the guide's other snippets |
| `split-button.html` | none | nothing |
| `split-button-open.html` | `open:#m` | opened the menu |

The Chrome reference is a screenshot of the same page in the same state: `chrome_refs` copies
the page, adds the script that puts it in the state (scroll, focus, type, showPopover) and
screenshots the copy, so the reference is Chrome's own rendering of the same CSS.

The guides' HTML and CSS are copied character for character, apart from five additions to
them: the Ahem face, the reset the guides ask for, `scroll-padding-top: 80px` from the
collapsing header's checklist, `overflow-anchor: none`, and the `.harness-spacer`. Each page also
carries a `<meta charset>` and the wrapper that declares the state and the tolerance.

What the harness adds, and why:

- **The Ahem face.** Every glyph is a box of the same size, so Chrome and ohmy lay the page
  out the same way and the comparison is about the CSS, not about the fonts. The text that
  differs is Ahem's edges, antialiased by Skia in Chrome and by Metal in ohmy.
- **`html, body { margin: 0 }`** (and `padding: 8px` for the button page). The reset the
  guides ask for; without it the pages start at the browser's margin and the two engines
  disagree about where the page begins.
- **`scroll-padding-top: 80px` on `.scroller`**, from the collapsing header guide's own
  accessibility checklist.
- **`overflow-anchor: none` on `.scroller`**, also from the harness and not from the guide.
  Chrome's scroll anchoring keeps the content still while the app bar shrinks, which moves the
  scroll offset the animation reads: a scroll of 100px ends at an offset of 12px, and which
  frame is captured depends on when the screenshot is taken. With anchoring off, both engines
  scroll the same distance and the mid-scroll states mean what they say. Chrome's anchoring is
  a browser feature ohmy does not implement; it is switched off here so the comparison is
  about the guide.
- **A `.harness-spacer` div, 200 pixels tall**, in the collapsing header's fixtures: the
  fifth thing the harness adds to the guides. The app bar's collapse shrinks the scroller's
  scroll range, and a browser clamps the scroll offset when the range shrinks under it, while
  ohmy does not. The spacer keeps the offset under test reachable in both engines, so the two
  scroll the same distance.
- **Scrollbars off** for the recipe renders, because Chrome is screenshotted with
  `--hide-scrollbars`. The other conformance areas are untouched.

## The results

| Recipe | States | Result | Tolerance |
| --- | --- | --- | --- |
| Collapsing header | 4 | 4 pass | `maxDifference=0-24;totalPixels=0-16000` (0-20000 when scrolled) |
| Split button | 2 | 2 pass | `maxDifference=0-200;totalPixels=0-2500` |
| Floating-label input | 4 | 4 fail | `maxDifference=0-16;totalPixels=0-16000` |

The tolerances are the two numbers WPT uses (`maxDifference`, `totalPixels`), declared per
page with `<meta name=fuzzy>`. What each one covers is below; nothing else is tolerated away.

The recipes area is 6 of 10 in `docs/conformance.md`. The four failures are the
floating-label input, and they are engine gaps, not tolerances: they are listed here rather
than hidden behind a wider tolerance.

## The reference that moved

Two things made a Chrome reference move: a scroll the harness staged the wrong way, and a band
Chrome paints over the bottom of every screenshot.

### The scroll

A recipe page that is scrolled is put into that state by a script: it sets the scroll offset the
page asks for, on the container the page names. The first version of that script set the scroll
while the page was still parsing, before Chrome's first frame, because Chrome's compositor
animates a programmatic scroll towards the offset the script sets and a scroll-driven animation
samples the offset the compositor has rather than the one the script asked for.

Setting the scroll while the page parses is worse than the problem it solved. The container's
scroll range is not the one it will have: the app bar collapses as the page scrolls and the
content it sits on shrinks with it, so a range that is not final clamps the offset. A scroll of
100 pixels landed on an offset of 12, and which frame the picture was taken in decided whether
the reference was the page scrolled to 100 or the page scrolled to 12.

The script now sets the scroll when the page has loaded, when the layout is final, and it sets
`scroll-behavior: auto` on the container first, so the scroll is where it was put rather than
an animation towards it. The offset is the one the page asked for, the picture does not depend
on which frame it was taken in, and the collapsing header's reference holds: `chrome_refs`
writes it, and the reftest that takes it twice finds the same picture twice.

**A second cause, still there.** The app bar's collapse shrinks the scroller's scroll range,
and a browser clamps the scroll offset when the range shrinks under it, while ohmy does not.
The offset the page asks for is therefore reachable in ohmy and not in Chrome; the harness's
`.harness-spacer` is what keeps it reachable in both.

### The band

Every headless Chrome screenshot has a band at the bottom: a copy of the page's top painted
over the last rows of the window. It is in every picture, its height moves from run to run, and
it is not part of the page. It is what made fifteen of the twenty-four references
unreproducible: two shots of one page differed by a thousand to three thousand pixels, all of
them in the band, with differences of the full 255. The band is always at the bottom of the
window and always a copy of the top of the page, so on a page whose bottom holds a line of
text the two shots differ by exactly that line, and on a page whose bottom is empty they differ
by nothing at all. Bands of 3, 4, 14, 16, 23 and 27 rows have been seen.

No flag removes it. `--disable-gpu`, `--disable-features=SkiaGraphite`, `--disable-lcd-text`,
`--disable-gpu-compositing`, `--headless=old`, `--deterministic-mode` and a longer
`--virtual-time-budget` each fixed one page and not the others. The harness repairs the
picture instead: the row above the band is copied down over the last thirty-two rows
(`chrome::repair`), and the rows it covers are left out of the comparison
(`compare::compare_above`). Two shots of one page then agree, and a reference is a picture of
the page rather than a picture of the page and a band.

Twenty-two of the twenty-four references hold after the repair. The two that do not are the
pages with a backdrop filter, where the blur itself is a hair different from run to run
(38 625 pixels, by up to 204, over the whole picture): `chrome_refs` names them and leaves
their references as they were, and the recipe references are all written and hold.

Thirty-two rows is the tallest band seen, twenty-seven, with room for one that grows. A band
taller than that shows: the two shots of such a page still differ, and `chrome_refs` names the
page instead of writing a reference that moves.

The cost is that the last thirty-two rows of a Chrome picture are not compared: they hold a
copy of the row above rather than what Chrome drew there. For these pages that row is the
background or the page's own edge, so little is lost, and the alternative, a reference that
moves, costs the comparison altogether.

**The guard.** `chrome_refs` shoots every page twice and writes a reference only when the two
pictures agree; the pages Chrome draws two ways are named in the run and the run fails.
`crates/ohmy_conformance/tests/recipes.rs` takes a recipe's reference twice and requires the
two to be the same bytes, so a reference that cannot hold cannot be committed.

## Collapsing header

**What matches Chrome.** The app bar sticks to the top of the scroller and collapses over the
first 100 pixels of scroll: 152px tall at rest, 64px at 100px, and it stays 64px at 200px. The
title shrinks from 32px to 22px over the same distance, the surface goes from white to the
Material 3 container tint `#e9eef6`, and the grid keeps the title at the bottom of the bar.
The animation is driven by the named scroll timeline (`scroll-timeline-name: --page` and
`animation-timeline: --page`) over `animation-range: 0 100px`, with no scroll listener.

The guide's third section is in the file too: the `@supports (animation-timeline: scroll())`
block with the `prefers-reduced-motion: no-preference` query. **The enhancement fires**: the
bar is 152px at rest, so the `@supports` block's rules are in force and the fallback (a 64px
bar from the start) does not. The query matches because the shim answers
`prefers-reduced-motion` from the host's media features, which say `no-preference` here.

The guide's second section (the `scroll(root)` variant) is in the file but not in force: the
third section comes later in the cascade and puts `animation-timeline: --page` back. Chrome
reads the same file the same way, so the two agree.

**What differs.**

- The text sits on a slightly different sub-pixel offset (the app bar's content box is
  rounded differently), so Ahem's glyph edges differ by up to 9/255 at rest and up to 16/255 in
  the scrolled states, where the text moves by a fraction of a pixel. About 15 400 pixels at
  rest and 19 900 when scrolled differ, all of them on the edges of the glyph boxes.
- At 50 pixels of scroll the interpolated bar colour is rounded one 255th differently:
  `rgb(244, 246, 250)` in ohmy against `rgb(244, 247, 251)` in Chrome. Chrome rounds the
  half up, ohmy rounds it down.

Both are renderer and rounding differences, and the declared tolerance covers them: the
pixels that differ are the antialiased edges of the text, and the largest difference on any
pixel is 9 (16 in the scrolled states).

**Rows in `docs/css-support-matrix.md`:** `scroll-timeline-name`, `animation-timeline`,
`animation-range`, `translate`, `scale`, `position: sticky` (parsed and ignored by the
engine alone; the document view turns the `PositionSticky` capability on, which is what the
bar needs), `scroll-padding-top` (the same), `dvh unit`.

## Split button

**What matches Chrome.** Clicking the chevron opens the menu in the top layer; the menu is
anchored under the split button (`top: anchor(bottom)`, `left: anchor(left)`,
`min-width: anchor-size(width)`), the chevron turns 180° while the menu is open
(`.split:has(+ :popover-open) .chev`), and the menu's buttons are laid out as the guide
writes them. The `.btn` variants of the guide's third section are in the page and are compared
with Chrome: the filled, tonal and outlined buttons all match.

**What differs.** The rounded corners are antialiased differently by Skia and Metal: the
corner pixels differ by up to 190/255, and 1 580 of the page's 480 000 pixels differ (2 342
with the menu open). The declared tolerance (`maxDifference=0-200;totalPixels=0-2500`) covers
that and nothing else.

**Not compared, and why.**

- **The hover layer.** The guide's `color-mix(in srgb, #415f91, white 8%)` hover is in the
  page, but headless Chrome's screenshot mode cannot hold the pointer over an element, so
  there is no reference to compare a hover state with.
- **The entry animation.** The guide's `@starting-style` block is taken out by the shim and
  nothing applies it yet (the support matrix's `@starting-style` note), so the menu appears
  without the fade and the slide. The exit side works: `transition-behavior: allow-discrete`
  with the `overlay` and `display` transitions is supported, so a closing menu stays visible
  while it fades.

**Rows in `docs/css-support-matrix.md`:** `anchor-name`, `position-anchor`, `anchor()`,
`anchor-size()` (parsed and ignored by the engine alone; the document's top layer resolves
them for elements in the top layer), `:popover-open`, `transition-behavior: allow-discrete`,
`display` transition, `color-mix(in srgb, ...)`, `rotate`, `translate`.

## Floating-label input

**What matches Chrome.** The label floats up and shrinks from 16px to 12px when the field has
the focus, and turns the brand blue while it does (`.field:focus-within label` through the
shim's `data-ohmy-focus-within` mirror). The focus ring (`input:focus-visible`), the caret
colour and the `:user-valid`/`:user-invalid` rules all reach the computed style.

**What differs, and why.** Four engine gaps, none of which is covered by the tolerance:

1. **The field is 4 pixels taller than Chrome's.** Chrome's text control has a content box of
   the font's own line height (15px for Ahem at 16px); ohmy's is 1.2em, 19.2px. With the
   guide's `padding: 24px 16px 8px` the field is 51.2px tall in ohmy against 47px in Chrome,
   and the `::after` underline, which sits at the field's bottom, is 4px lower. What would
   fix it: the engine should give a text control the line height its font reports, as Chrome
   does, instead of 1.2em.
2. **The underline is painted while the field is at rest.** The guide hides it with
   `scale: 0 1`. The computed value is `0 1`, but the transform that reaches the painter has
   no scale: a `scale` of zero is dropped (a `scale: 0.5`, and a `scale: 0.5 1`, are
   applied). So the 2px blue line is drawn at full width under a field that has no focus.
   What would fix it: the engine should not drop a zero scale factor when it resolves the
   used transform.
3. **A field with text but no focus keeps its label down.** The guide floats the label of a
   filled field with `.field:has(input:not(:placeholder-shown)) label`. The engine mirrors
   `:placeholder-shown` into an attribute on every resolve, but the ancestor that matches
   `:has()` is not restyled when the value changes, so the label stays where it was. While
   the field has the focus the label is up anyway, so the pattern still reads correctly; what
   is missing is the filled-and-blurred state.
4. **The field cannot be clicked into.** The app bar's `::after` is scaled to zero, and a box
   scaled to zero takes the pointer events meant for the input: no click anywhere on the field
   focuses it. Blitz honours `pointer-events: none`, so the guide's `pointer-events: none`
   on the label is fine, but the `::after` has none, and a zero-scaled box should not be hit
   at all. A keyboard user reaches the field with Tab.

**The controls page** (the guide's second, third and fourth sections) fails for one more
reason:

5. **The textarea is 6 pixels tall against Chrome's 81.** The guide sets
   `min-height: 3lh` and `max-height: 12lh` on it, and both are dropped by the engine: the
   computed `min-height` is `0px`, because Stylo's servo build cannot resolve the `lh` unit
   against `line-height: normal`, which is what the guide leaves in place (the `lh` unit
   works when the line height is a number, as the support matrix's row shows). The field is
   also not grown to its content: it is 306px wide against Chrome's 84px, so the shim's
   `field-sizing: content` did not reach this layout either. What would fix it: give Stylo
   the element's line height, so `lh` resolves, and let the shim's field sizing reach the
   layout.

**Rows in `docs/css-support-matrix.md`:** `:focus-within`, `:placeholder-shown`,
`:user-valid`, `:user-invalid`, `:focus-visible`, `:has()`, `translate`, `scale`,
`caret-color`, `accent-color`, `field-sizing: content`, `lh unit`,
`transition-behavior: allow-discrete`.

## The accessibility checklists

Each guide ends with a checklist. What the engine can be asked, it answers:

| Guide | Item | Result |
| --- | --- | --- |
| Collapsing header | `prefers-reduced-motion` wraps the scroll-linked resizing | the query is answered and the enhancement fires |
| Collapsing header | `scroll-padding-top: 80px` on `.scroller` | the declaration is in force (the document turns the `ScrollPadding` capability on) |
| Collapsing header | `z-index` and an opaque background on the bar | as written |
| Collapsing header | semantic `<header>` and `<h1>` | as written |
| Floating label | font size of 16px or more on inputs | as written |
| Floating label | `<label for>` paired with `id` | every label in the fixtures names a field that exists (a test) |
| Floating label | `pointer-events: none` on the label | honoured (Blitz) |
| Floating label | `:invalid` kept for `:user-invalid` | the mirror is set only after the reader has interacted |
| Split button | `type="button"` on every button | every button in the fixtures says it (a test) |
| Split button | `aria-label` on the icon-only trigger | the chevron is named (a test) |
| Split button | `:focus-visible` for the focus ring | honoured through the shim's mirror |
| Split button | `prefers-reduced-motion` shortens the transitions | not done: the media query is answered, but nothing shortens a transition |
| Split button | hit targets of at least 40px | the buttons are 40px tall |

## The tests

- `crates/ohmy/src/adapters/primary/document/recipes_tests.rs` drives the three guides in
  GPUI's test harness: the bar collapses as the page scrolls (152, 108, 64, 64), the title
  shrinks with it, the label floats when the field has the focus, the field takes the keyboard
  and keeps what is typed, the chevron opens the menu and turns, the menu sits under its
  anchor, Escape closes it, and the three checklist items above are checked. Run them with
  `cargo test -p ohmy --features document recipes`.
- `crates/ohmy_conformance/tests/recipes.rs` checks the fixtures themselves: that every
  guide is a fixture with the states above, that every fixture has a Chrome reference, that a
  recipe's Chrome reference is the same picture twice, and that the checklist items hold in
  the markup. The two reference checks need Chrome, so they run on macOS only. Run them with
  `cargo test -p ohmy_conformance recipes`.
- `crates/ohmy/examples/css_recipes.rs` shows the three guides in one window, as tabs, with
  one theme in front of them. Run it with
  `cargo run -p ohmy --example css_recipes --features document`.

## What the report does not cover

- **Linux.** The Chrome references were taken on macOS. There is no Chrome on the Linux image
  this was built on, so `fixtures/recipes/` has no `.linux.png` files and the recipe
  fixtures report "no Chrome reference" there. The other conformance areas have their Linux
  references.
- **Hover states.** See the split button above.
- **The fonts.** The pages use the Ahem face, so the comparison is about layout and paint,
  not about text shaping.
