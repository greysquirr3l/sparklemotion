# Scroll snapping

`scroll-snap-type`, `scroll-snap-align` and `scroll-snap-stop` make a scroll container come
to rest on the positions its elements define. Sparklemotion implements all three, on both axes, with
both strictnesses and with the `always` barrier.

## What a document can say

```html
<style>
  .carousel {
    overflow-y: scroll;
    scroll-snap-type: y mandatory;
  }
  .carousel > * {
    scroll-snap-align: start;
    scroll-snap-stop: always;
  }
</style>
```

| Property | What Sparklemotion reads |
| --- | --- |
| `scroll-snap-type` | `x` or `inline`, `y` or `block`, `both`; each with `proximity` (the default) or `mandatory` |
| `scroll-snap-align` | `start`, `center`, `end`; the first value is the block axis, the second the inline one, and one value applies to both |
| `scroll-snap-stop` | `normal` (the default) and `always` |

The style engine drops all three at parse time, so the CSS shim moves each declaration to
`--sparklemotion-scroll-snap-type`, `--sparklemotion-scroll-snap-align` and `--sparklemotion-scroll-snap-stop` first.
See [the CSS shim](css-shim.md) for how that works, and
[the CSS support matrix](css-support-matrix.md) for what the engine does with them on its own.

## The rules

- A **mandatory** container never rests between its positions. A scroll moves it to the next
  position in the direction of the scroll, so a carousel advances one item per scroll and
  never comes to rest halfway between two.
- A **proximity** container moves freely while the scroll runs and comes to rest on the
  nearest position when the scroll ends, so a small scroll comes back where it came from and
  a long one advances.
- An **absolute** scroll takes the nearest position whichever way it points, because it goes
  to a place rather than moving from one. Home, End and `HtmlDocument::scroll_to` are
  absolute scrolls; a wheel, a trackpad and the arrow and page keys are relative. (The
  scrollbar thumbs are painted, not dragged, so there is no drag to classify yet.)
- A **barrier** is an area marked `scroll-snap-stop: always`. A relative scroll stops at the
  first barrier it would pass over, so it cannot skip past that area. An absolute scroll does
  not: it lands on the nearest position.
- An area belongs to the **nearest ancestor that sets `scroll-snap-type`**. A box that sets
  it captures the areas below it, so they snap in that box and not in an outer scroller.
- A position the container **cannot reach** is ignored. A position outside the scroll range
  is not a position, and a mandatory container with no reachable position behaves as if it
  had `scroll-snap-type: none`.
- The **snapport** is the scrollport less the `scroll-padding` on each side, so an area
  comes to rest with the padding clear. The shorthand gives top, right, bottom and left,
  a longhand overrides the side it names, and the logical names are read as the physical
  ones they map to in a horizontal writing mode. A padding is read in every unit Sparklemotion can
  resolve: pixels, a percentage of the scrollport, an `em` or a `rem`, the viewport units,
  a `calc()` over them, and the comparison functions `min()`, `max()` and `clamp()`.

## How a scroll comes to rest

1. **The shim** moves the three declarations to their `--sparklemotion-*` custom properties, so they
   survive the cascade instead of being dropped.
2. **The display list builder** (`engine/display_list/snap.rs`) reads them back from the
   computed style, finds the scroll containers of the document, and collects the areas under
   each of them. It knows the geometry of every box and the scroll range of every frame, so
   it can work out where each area sits when the container is scrolled to it. It reads the
   `scroll-padding` of each container too, and insets its snapport by it.
3. **The presenter** (`application/present_frame.rs`) holds the containers and clamps every
   scroll. A scroll that moves — a wheel, a key, a trackpad — is relative: a mandatory
   container is pulled onto its next position as the scroll happens, and a proximity
   container is left where the scroll put it. A scroll to a place — Home, End, or
   `HtmlDocument::scroll_to` — is absolute: it takes the position nearest to it, whichever
   way it points, and passes over the areas marked `scroll-snap-stop: always`.
4. **The document view** (`adapters/primary/document/model.rs`) watches for the scroll to
   stop. GPUI has no scroll-end event, so the view counts the idle time since the last
   scroll: after 120 ms without one, it asks the presenter where the container should come
   to rest.
5. **The presenter** moves the container there over 0.25 s, easing out, and the view keeps
   the engine's own offset in step with it so that hit testing and the next build agree with
   what is on screen.

The rule itself lives in `src/domain/snap.rs` as pure functions of the offsets, so the same
scroll always snaps the same way and a test can say what it will do without a window.

## Known differences from Chrome

- **The end of a scroll is guessed.** Chrome knows when a scroll ends exactly; Sparklemotion counts
  120 ms of quiet and treats that as the end. A scroll that is still coasting when the timer
  expires snaps early, and a scroll that pauses for longer than the timer snaps before the
  user meant it to.
- **A proximity container always comes to rest.** Chrome only pulls a proximity container to
  a position when the scroll ends close enough to one, roughly within half the gap between
  two positions. Sparklemotion always rests on the nearest one, so a scroll that ends in the middle of
  a long stretch still moves.
- **The WPT scroll-snap tests are not in the conformance harness.** They are script-driven
  (`scrollBy`, `scrollTo`, and a check of `scrollTop`), and the harness compares rendered
  pixels, so the folder cannot be imported as it stands. The numbers those tests expect are
  written out as Rust tests instead.
- **A padding in a font metric or a container unit is read as no padding.** `ex`, `ch`
  and `lh` need the font's own measures and `cqw` needs the container's, and the engine
  has neither to hand here. Every other unit is read.
- **A `clamp()` bound of `none` is not read.** The keyword is new in CSS Values 4 and the
  browsers are still picking it up, so a bound that says "no bound" makes the padding
  unreadable here.
- **A physical longhand wins over a logical one.** Each name becomes its own custom
  property, so which of the two was written last is lost, and the physical one is taken.

## Where the code is

| Piece | Where |
| --- | --- |
| The rules | `crates/sparklemotion/src/domain/snap.rs` |
| Reading the padding | `crates/sparklemotion/src/adapters/secondary/engine/computed.rs` |
| Resolving a length | `crates/sparklemotion/src/adapters/secondary/engine/computed/length.rs` |
| Collecting the areas | `crates/sparklemotion/src/adapters/secondary/engine/display_list/snap.rs` |
| The scroll to a place | `crates/sparklemotion/src/domain/scroll.rs` (`scroll_to`, `frame_at`) |
| Clamping the scroll and the settle | `crates/sparklemotion/src/application/present_frame.rs` |
| The scroll-end timer | `crates/sparklemotion/src/adapters/primary/document/model.rs` |
| The shim | `crates/sparklemotion/src/adapters/secondary/css_shim/` |

## Tests

- `crates/sparklemotion/src/domain/snap/tests.rs` — the rules: one position per scroll, the barrier,
  the nearest position, the axes apart, the positions a container cannot reach, and the
  snapport a padded container uses.
- `crates/sparklemotion/src/adapters/secondary/engine/computed.rs` — the padding: the shorthand's
  sides, a longhand over the shorthand, the logical names, and the lengths they carry.
- `crates/sparklemotion/src/adapters/secondary/engine/computed/length.rs` — the lengths: a percentage
  of the scrollport, a font size for an `em` and a `rem`, the arithmetic of a `calc()`, and
  the comparisons `min()`, `max()` and `clamp()` make, with the sums that are not lengths
  rejected.
- `crates/sparklemotion/src/adapters/secondary/engine/tests/scroll_snap.rs` — the collector: which
  areas belong to which container, a carousel that advances one item per scroll, a scroll
  to a place that takes the nearest position and passes over the barrier, and the snapport
  a container with `scroll-padding` gets.
- `crates/sparklemotion/src/adapters/primary/document/scroll_snap_tests.rs` — the same in a window: the
  End key takes the container to its last position, `scroll_to` takes the position
  nearest to the place it was given, and a container with `scroll-padding` comes to rest
  with the padding clear.
- `crates/sparklemotion/src/adapters/secondary/engine/tests/matrix/rows_values.rs` — the three
  properties reach the computed style through the shim, and `@supports` answers for them
  truthfully.
