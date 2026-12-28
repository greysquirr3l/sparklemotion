# The CSS shim

`crates/sparklemotion/src/adapters/secondary/css_shim/` sits between author CSS and the engine. Blitz
beta.4 and its Stylo 0.22 parse several features they never implement, and answer
`@supports` true for them; others are compiled out of Stylo's servo build and dropped by the
parser. The shim rewrites author CSS so that:

- what the engine cannot match reaches it in a form it can,
- what Sparklemotion must implement itself is taken out and reported,
- every `@supports` and `@media` answer is truthful.

It was added after the T06 evaluation found about 20 such features in the CSS guides and the
pattern_lab pages. The alternatives were to accept the gaps or fork Blitz; the user chose the
shim.

The shim has no Blitz or Stylo types. It tokenises with `cssparser` 0.38, the tokenizer Stylo
uses, so Sparklemotion and the engine agree on where every token starts and ends.

## Where it runs

Every author stylesheet and `style` attribute passes through it before the engine sees it:

| Source | Where | Notes |
| --- | --- | --- |
| `EngineDocument::add_stylesheet` | `engine/document.rs` | then the CSS scan (limits, number clamp, `@import` cut) runs on the output |
| `<style>` text in the HTML source | `engine/shim.rs`, `shim_parsed_tree`, right after the parse | the source scan already measured the original; the output is measured again |
| `style` attributes in the HTML source | same | the output is held to `max_inline_style_bytes` again |
| `set_text` and `append_text` under `<style>` | `engine/mutation.rs` | |
| `set_attribute(node, "style", ...)` | `engine/mutation.rs` | |
| `set_style_property` | `engine/mutation.rs` | a dropped property is set as `--sparklemotion-<property>` |
| linked and imported stylesheets | `engine/admission.rs` | shimmed once, with the media features the document was created with (see "Known gaps") |
| `EngineDocument::supports` | `engine/query.rs` | the condition is rewritten like an `@supports` prelude |

`EngineOptions::raw_css` (or `with_raw_css()`) turns the shim off. Only the support matrix and
diagnostics should do that: a raw document answers `@supports` true for features that do not
work, and never matches `:focus-within` or `:focus-visible`.

## Rewrite rules

Every change is a byte-range edit of the original text. Nothing is re-serialised, reformatted
or reordered, and anything the shim does not recognise passes through untouched. CSS the shim
has nothing to rewrite comes out byte for byte as it went in: a property test checks that on
random CSS, and `shim_fixture_*` checks it on the guide fixtures and on any page in
`SPARKLEMOTION_FIXTURE_DIR`.

### Pseudo-classes the engine never matches

Blitz hard-codes these to false. The shim rewrites them to attribute selectors anywhere in a
selector list: inside `:is()`, `:not()`, `:has()`, `:where()`, `:nth-child(... of ...)`, and in
nested rules. Pseudo-elements (`::placeholder`), strings and comments are left alone.

| Pseudo-class | Rewritten to | Who sets the attribute |
| --- | --- | --- |
| `:focus-within` | `[data-sparklemotion-focus-within]` | the engine, on `set_state(_, Focus, _)`: on the element and every ancestor, cleared from ancestors that no longer contain a focused element |
| `:focus-visible` | `[data-sparklemotion-focus-visible]` | the engine, on `set_state(_, FocusVisible, _)` |
| `:placeholder-shown` | `[data-sparklemotion-placeholder-shown]` | the engine, on every `resolve` after a change: an `input` or `textarea` with a `placeholder` (a single space counts) and an empty value, not while an IME composition is open |
| `:user-valid`, `:user-invalid` | `[data-sparklemotion-user-valid]`, `[data-sparklemotion-user-invalid]` | the engine, on `resolve`, for a control recorded with `mark_interacted` (the document view records changing and leaving a field, toggling, choosing, and trying to submit) |
| `:valid`, `:invalid` | `[data-sparklemotion-valid]`, `[data-sparklemotion-invalid]` | the engine, on `resolve`, from constraint validation (`required`, `pattern`, `minlength`, `maxlength`, `min`, `max`, `step`, `type=email/url/number`) |
| `:required`, `:optional` | `[data-sparklemotion-required]`, `[data-sparklemotion-optional]` | the engine, on `resolve`, on `input`, `textarea` and `select` |
| `:popover-open` | `[data-sparklemotion-popover-open]` | T19 (window-integration) |
| `:open` | `[data-sparklemotion-open]` | T19 |

```css
/* before */
.field:focus-within label,
.field:has(input:not(:placeholder-shown)) label { translate: 0 -10px }
.split:has(+ :popover-open) .chev { rotate: 180deg }

/* after */
.field[data-sparklemotion-focus-within] label,
.field:has(input:not([data-sparklemotion-placeholder-shown])) label { translate: 0 -10px }
.split:has(+ [data-sparklemotion-popover-open]) .chev { rotate: 180deg }
```

The mirror attributes are ordinary attributes, so `attribute()` and `dataset()` show them
(`dataset` lists `sparklemotion-focus-within`). `css_shim::mirror_attribute(":focus-within")` gives an
attribute's name.

### Properties the engine drops

Stylo's servo build drops these at parse time. Each declaration of one is renamed to
`--sparklemotion-<property>` with its value as written, so it cascades and the owning task reads it back
with `computed_style(node, "--sparklemotion-<property>")`.

| Properties | Inherit | Owner |
| --- | --- | --- |
| `accent-color` | yes | T13 |
| `field-sizing` | no | T13 |
| `scroll-padding` and its 10 longhands, `scroll-margin` and its 10 longhands | no | T12 |
| `scroll-snap-type`, `scroll-snap-align`, `scroll-snap-stop` | no | T31 (scroll-snap) |
| `scroll-timeline`, `scroll-timeline-name`, `scroll-timeline-axis`, `view-timeline`, `view-timeline-name`, `view-timeline-axis`, `view-timeline-inset`, `timeline-scope`, `animation-range` | no | T14 |
| `anchor-name`, `anchor-scope`, `position-anchor`, `position-try`, `position-try-order`, `position-visibility` | no | T19 |
| `text-wrap`, `text-wrap-style` | yes | T08 (known gap) |

One declaration is added rather than moved: after an `animation-timeline` that names a scroll
or view timeline the shim writes `animation-duration:0s`. The engine would otherwise run an
animation that has a duration on the clock as well, and an engine animation outranks the inline
overrides Sparklemotion writes for the scroll-driven one (`engine/timelines.rs`). A single-iteration
scroll-driven animation spans its whole range whatever its duration says, so nothing is lost;
a later `animation` shorthand resets the timeline to `auto` along with the duration.

Two more properties move though the engine parses them: `appearance` and `-webkit-appearance`.
Stylo keeps them behind a Servo pref that is off, so they parse and are never applied. The document
view reads `--sparklemotion-appearance` (and `--sparklemotion--webkit-appearance`) to turn a control's native look
off for `appearance: none`; `@supports` keeps the engine's answer. `--sparklemotion-accent-color` is
registered as `auto | <color>`, so it reads back computed (`rgb(..)`) for the code that paints
with it.

A declaration of any property whose value calls `anchor()` or `anchor-size()` moves the same
way (`top: anchor(bottom)` becomes `--sparklemotion-top: anchor(bottom)`). Its real property is then
not set at all, so the engine does not apply a wrong value.

```css
/* before */
.f { accent-color: #415f91; field-sizing: content }
.tip { position: absolute; top: anchor(bottom); left: 0 }

/* after */
.f { --sparklemotion-accent-color: #415f91; --sparklemotion-field-sizing: content }
.tip { position: absolute; --sparklemotion-top: anchor(bottom); left: 0 }
```

Every name is registered once per document with `@property` in a user-agent stylesheet
(`css_shim::registration_css()`), with `inherits` matching the real property. The registrations
also hold for `style` attributes and for sheets a loader returns. `syntax` is `"*"`, so the
value is kept as written and not validated. The inset, sizing and margin properties are
registered as not inheriting for the `anchor()` case. Any other property moved for `anchor()`
is not registered, so its custom property inherits.

`css_shim::tests::fixtures::shim_moves_only_properties_the_engine_rejects` fails when a Blitz
or Stylo upgrade starts parsing a listed property. That property must then leave the list.

### Rules taken out

`@starting-style` (top-level or nested in a rule) and `@container` are removed from the
stylesheet and returned as `ExtractedRule`s. `EngineDocument::css_extracted_rules()` lists
them, for T14 and an optional container-query polyfill. The engine would otherwise parse
`@starting-style` and never apply it, and Blitz's container-size query is a stub.

Sparklemotion adds the `@starting-style` rules back as one generated stylesheet
(`engine/starting_style.rs`), each rule matching only an element marked
`data-sparklemotion-starting` through `:where()`, so it adds no specificity and keeps its `@media` and
`@supports` headers. A resolve after an edit marks the elements those rules match that are
appearing (never styled, or not displayed at the last resolve) for one cascade and unmarks them
for a second at the same time, so the engine transitions from the starting values.

`@keyframes` rules stay in the stylesheet and are also reported (`css_keyframes(name)`), for the
scroll-driven animations Sparklemotion runs itself (`engine/timelines.rs`).

```rust
pub struct ExtractedRule {
    pub kind: ExtractedKind,         // StartingStyle | Container { condition }
    pub conditions: Vec<String>,     // enclosing @media/@supports/@layer headers, rewritten
    pub styles: Vec<ExtractedStyle>, // { selectors, declarations, location }
    pub location: SourceLocation,    // the at-keyword in the original text
}
```

`ExtractedStyle::selectors` is the path of enclosing style rules, outermost first, in the form
the engine matches (`.a[data-sparklemotion-focus-within]`). A declaration has its `name`, its `value` as
written, and an `important` flag.

### `@supports`

Each leaf of a condition that names a feature in the capability table is replaced with
`(display: block)` (true) or `(not (display: block))` (false). `and`, `or`, `not`, nesting and
every other leaf keep their meaning, and the engine evaluates the rest. When a capability is
implemented and the engine parses the declaration (`position: sticky`), the leaf is left for
the engine, which also checks the value. For a dropped property the shim answers true itself.

`selector(...)` works the same way. If every mirrored pseudo-class in it is implemented, those
pseudo-classes are rewritten in place and the engine judges the rest. Otherwise the leaf is
false.

```css
/* before */
@supports (animation-timeline: scroll()) { .appbar { animation: collapse linear both } }
@supports not (animation-timeline: scroll()) { .appbar { position: fixed } }
@supports selector(:focus-visible) { ... }

/* after, today */
@supports (not (display: block)) { .appbar { animation: collapse linear both } }
@supports not (not (display: block)) { .appbar { position: fixed } }
@supports selector([data-sparklemotion-focus-visible]) { ... }
```

### `@media`

`prefers-reduced-motion`, `prefers-color-scheme`, `hover` and `any-hover` leaves are answered
from the caller's `MediaFeatures` (`motion`, `color_scheme`, `hover`). Each is replaced with
`(min-width: 0px)` (true) or `(not (min-width: 0px))` (false). The false form is a valid
feature that is false, so `(hover: none) or (min-width: 900px)` still works. Stylo has no
`prefers-reduced-motion`, and Blitz always hovers. An unknown value
(`prefers-reduced-motion: sideways`) is left for the engine, which makes the query false, as a
browser does.

Because the output depends on the media features, the document keeps the original text of
every `<style>` text node. When `set_media` changes one of those four features, the sheets
that use them are shimmed again from the original and their text replaced, and Blitz
re-parses just those sheets. A resize changes none of them, so it never re-runs the shim.

### `::placeholder`

Blitz never computes `::placeholder` styles and draws no placeholder. The display list builder
paints an empty field's `placeholder` itself, laid out with a copy of the field's own editor
(see `display_list/placeholder.rs`), in Chrome's `#757575`. A rule whose selectors use
`::placeholder`, `::-webkit-input-placeholder` or `::-moz-placeholder` loses the pseudo-element,
so it selects the field, and its declarations move to `--sparklemotion-placeholder-<property>`.
`--sparklemotion-placeholder-color` is registered as a colour and is the colour the placeholder is
painted in. `opacity` scales that colour's alpha, and `font-style` and `font-weight` restyle the
copied editor; other properties are kept but not read. The copy is laid out with a clone of the
document's font context, whose collection is shared with Blitz's, so a placeholder in an
`@font-face` font finds it under the family the rule names, WOFF and WOFF2 included.

### `background-clip: text`

Stylo's servo build has no `text` value for `background-clip` and drops the declaration, so the
gradient-text idiom painted a block. A
`background-clip`, `-webkit-background-clip` or `background` declaration whose value has the
`text` keyword keeps the rest of its value for Stylo (in `background-clip` each `text` becomes
`border-box`; in `background` it is left out) and gains `--sparklemotion-background-clip` (registered, not
inherited) with one entry per layer, `text` or `border-box`:

```css
.a { background-clip: padding-box, text }
.b { background: linear-gradient(red, blue) text }
/* becomes */
.a { background-clip: padding-box, border-box, padding-box, border-box, /* ...32 entries */;
     --sparklemotion-background-clip: border-box, text }
.b { background: linear-gradient(red, blue) ; background-clip: border-box, /* ...32 entries */;
     --sparklemotion-background-clip: text }
```

Only the layers listed as `text` are cut to the glyphs; the others paint with their own box
(`text` stands for `border-box`, the box the clip is drawn over). The real `background-clip`
is set to the layers' boxes repeated to 32 entries, a list no real background has. Any later
`background` or `background-clip` that wins the cascade replaces it, from any stylesheet, a
loaded sheet or a `style` attribute, and the display list builder clips to text only while
the 32-entry list is still there. So declarations that do not clip to text are never
rewritten. A sheet that clips to text sets the `BackgroundClipText` feature; only then does the
display list builder look for the elements, from their computed style (pseudo-elements
included).

### Optical size (`font-optical-sizing: auto`)

Blitz hands Parley only `font-variation-settings`, so a variable font with an `opsz` axis (San
Francisco, the `system-ui` face on macOS) was laid out at its default optical size, about 4-5%
narrower than Chrome, which uses the font size. The engine turns on Stylo's
`layout.variable_fonts.enabled` pref (without it Stylo drops both font properties), and a
user-agent rule gives every element

```css
font-variation-settings: var(--sparklemotion-opsz, "opsz" calc(1em / 1px)),
  var(--sparklemotion-font-variation-settings, var(--sparklemotion-opsz, "opsz" calc(1em / 1px)));
```

so the optical size is recomputed from each element's own font size. Both custom properties are
registered to inherit, so author values inherit and cascade as the real properties do:

| Author writes | The shim writes |
| --- | --- |
| `font-variation-settings: <list>` | `--sparklemotion-font-variation-settings: <list>` (its own `opsz` comes later and wins) |
| `font-variation-settings: normal` | `--sparklemotion-font-variation-settings: initial` |
| `font-optical-sizing: ...` | unchanged, and the sheet is noted as using it |
| `font: ...` | the shorthand, then the author axes reset and the composed value again |

`font-optical-sizing` is left for Stylo, which cascades it in full: `var()`, the `font`
shorthand's reset, inline styles. After each cascade of a document that uses it
(`engine/optical.rs`), the engine compares every element's computed value with its parent's and
sets `data-sparklemotion-opsz="auto"` or `"none"` where they differ, then cascades once more if a mark
changed. User-agent rules turn the mark into the `opsz` entry: `none` holds `"spkl" 0`, an axis no
font has, and `auto` unsets it. Documents that never mention the property skip the pass.

`set_style_property` and `remove_style_property` go through the same mapping
(`css_shim::inline_declarations`, `css_shim::inline_names`): an inline `font-variation-settings`
lands in its custom property, an inline `font` shorthand resets the author's axes, and removing a
property also removes what was written in its place. Removing a moved property such as
`accent-color` used to leave its `--sparklemotion-*` copy behind.

### Quirks-mode values

A document with no doctype, or with a doctype from before HTML 4, is a quirks-mode document
(the quirks standard, <https://quirks.spec.whatwg.org/>). Chrome reads two kinds of value
differently in quirks mode, and the shim reads them the way Chrome does:

| Author writes | Chrome reads | The shim writes |
| --- | --- | --- |
| `width: 10` | 10px | `width: 10px` |
| `margin: 10 20` | 10px 20px | `margin: 10px 20px` |
| `color: f00` | red | `color: #f00` |
| `background-color: 00f` | `#00000f` | `background-color: #00000f` |

The length rule (CSS Values 4, Appendix C) covers the properties that appendix lists, and the
colour rule (CSS Color 4, Appendix B) covers the `color`, `background-color` and
`border-*-color` properties. A name of three or six hex digits is a colour the way `#f00` is
one, and a value that starts with a digit is a number or a dimension, which Chrome reads as the
number of the colour.

The rules are off in a standards-mode document, where such a value is invalid and the
declaration is dropped. The shim reads the value with the `cssparser` tokenizer and writes the
value the browser's parser would have read, so nothing is reformatted: the number keeps its
digits and gains the unit, and the colour keeps its digits and gains the hash.

## The capability table

`Capabilities` (`css_shim/capabilities.rs`) says what Sparklemotion and the engine really implement. A
document takes it from `EngineOptions::capabilities`, and `css_capabilities()` returns it.

| Capability | Covers | Today | Owner |
| --- | --- | --- | --- |
| `:has()` | engine pref (T06) | true | not in the table; the engine answers |
| `FocusWithin` | `:focus-within` | true | T17 |
| `FocusVisible` | `:focus-visible` | true | T17 |
| `PlaceholderShown` | `:placeholder-shown` | true | T13 (document-forms) |
| `UserValidity` | `:user-valid`, `:user-invalid` | true | T13 |
| `ConstraintValidation` | `:valid`, `:invalid`, `:required`, `:optional` | true | T13 |
| `PopoverOpen` | `:popover-open` | false | T19 (window-integration) |
| `Open` | `:open` | false | T19 |
| `AnchorPositioning` | `anchor-name`, `position-anchor`, `anchor()`, `anchor-size()`, `position-area`, `position-try*` | false | T19 |
| `ScrollDrivenAnimations` | `scroll-timeline-*`, `view-timeline-*`, `timeline-scope`, `animation-range*`, `animation-timeline: scroll()` / `view()` / a named timeline | true | T14 (css-animations) |
| `StartingStyle` | `@starting-style` | true | T14 |
| `PositionSticky` | `position: sticky` | true in `HtmlDocument` | T12 (document-input) |
| `ScrollPadding` | `scroll-padding*`, `scroll-margin*` | true in `HtmlDocument` (`scroll-padding-top` of the document, and the snapport of a snapping container) | T12 |
| `ScrollSnap` | `scroll-snap-type`, `scroll-snap-align`, `scroll-snap-stop` | true | T31 (scroll-snap) |
| `AccentColor` | `accent-color` | true | T13 |
| `FieldSizing` | `field-sizing` (`content`: the engine sets the field's `height` from its text after the cascade, clamped by `min-height` and `max-height`) | true | T13 |
| `Counters` | `counter-increment`, `counter-reset`, `counter-set`, `content: counter()` | false | known gap: generated counter content is not implemented |
| `TextWrap` | `text-wrap`, `text-wrap-style` | false | known gap |
| `ContainerQueries` | `@container`, `container-type`, `container-name`, `container` | false | known gap: an optional polyfill |

When an owning task lands its behaviour, it flips the default in `Capabilities::default()` and
adds a test that the `@supports` answer is now true and the behaviour works. A capability that
only the document view provides (sticky positioning resolves when the view paints, focus
scrolling is the view's) is flipped in `HtmlDocument::capabilities()` instead, so a bare
`EngineDocument`, whose own geometry does not include it, keeps answering false. The view reads the
document's `scroll-padding-top` from the custom properties the shim moves the padding to,
so the shorthand and the logical names are read as well as the longhand, and the lengths in
them are resolved against the viewport and the font sizes.
`engine::tests::matrix` renders the support matrix for the engine alone and with the shim, and
fails on any `@supports` answer that claims support the engine and Sparklemotion lack.

## Cache

`ShimCache` keeps the 64 most recent results, at most 8 MiB of text. The key is:

- the text,
- whether it is a stylesheet or a `style` attribute,
- the `ShimEnvironment`: the three media features above, and the capabilities,
- the `ShimLimits`.

A hit compares the whole text, so a hash collision costs a walk, never a wrong result.
Switching the colour scheme back and forth re-uses the earlier results.

## Limits, diagnostics and hostile CSS

The shim reads untrusted CSS. It never panics, and recursion is capped at 64 nested blocks (and
at `max_css_nesting_depth`). Blocks it does not enter are read iteratively inside `cssparser`,
so deep nesting costs no stack.

| Limit | What the shim does |
| --- | --- |
| `max_css_input_bytes` | The CSS text the document's `<style>` nodes hold, together. Over it, the call fails with `EngineError::LimitExceeded { limit: CssInputBytes, .. }`. Removing a `<style>` element or replacing its text frees its share. |
| `max_css_rewrites` | Edits across the document's stylesheets. Past it the rest of the text passes through, with a `RewriteLimit` diagnostic at the first edit that did not fit. |
| `max_css_rules` | Style rules walked per sheet. Past it the rest passes through, with a `RuleLimit` diagnostic. The CSS scan then refuses the sheet anyway. |
| `max_css_nesting_depth` | Deeper blocks pass through, with a `NestingLimit` diagnostic. |
| `max_stylesheet_bytes`, `max_inline_style_bytes` | Applied again to the shim's output, which can be longer than its input. |

Malformed CSS (unterminated strings, blocks, comments, `url(`, stray closing brackets, bad
escapes, huge numbers) passes through. A rule holding a token CSS cannot recover from is
reported as `UnparseableRule`. Each diagnostic cites a line and column (counted in characters)
and the byte offset in the original text. `take_css_diagnostics()` returns up to 256 per call.

Tests: a random-bytes property test, a property test that random inert CSS around a rewritten
rule changes only at the rewrite, and a pathological corpus (5 000 nested parentheses in
`@supports`, `@media` and selectors, 20 000-item selector lists, 60 000 rules, unterminated
input).

## Known gaps

- **Counters**: `counter()` content is not generated. `@supports (counter-increment: c)` is
  false.
- **`@container`**: rules are extracted and reported but not evaluated. The pattern_lab
  responsive demo needs the optional polyfill.
- **Loaded stylesheets and media changes**: a sheet a loader returns is shimmed once, with the
  media features in effect when the document was created. A later `set_media` does not re-run
  it, so `prefers-reduced-motion` in a linked sheet keeps its first answer. Inline `<style>`
  and `add_stylesheet` sheets do follow the change.
- **`@import ... supports(...) <media>`**: the conditions of an `@import` are not rewritten.
- **`text-wrap: nowrap`**: the shorthand is moved to `--sparklemotion-text-wrap` with every other value,
  although the engine supports `text-wrap-mode`. Rewriting `nowrap` and `wrap` to
  `text-wrap-mode` is a possible later improvement.
- **A sheet split over several text nodes**: each text node is shimmed alone, so a rule that
  spans two of them (only possible through `append_text`) is not rewritten.

## Upgrade notes

- Blitz beta.5 (published 2026-11-24) and beta.6 (2026-11-27) add a real `:focus-within`
  matcher that reads the `FOCUS_WITHIN` state bit, and nothing else on this page. Once beta.6
  clears the dependency cooldown, the shim can switch `:focus-within` to the engine's own bit
  behind a capability flag and stop rewriting it. This task does not upgrade.
- Stylo 0.25 adds a servo `prefers-reduced-motion` media feature, but it needs a Blitz release
  that exposes the `Device`. Until then the shim answers it.
