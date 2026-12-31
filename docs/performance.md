# Performance

Sparklemotion renders documents at 120 fps. This page says what a frame is allowed to cost, which
layer spent the time, how to measure it, and which parts of the work are known to miss the
budget.

## The frame budget

At 120 fps a frame has **8.33 ms**. A document frame spends it in four layers, and the
engine and the painter each account for their own:

| Layer | What it does | Who measures it |
| --- | --- | --- |
| `resolve` | The cascade, the layout, and the animations that the new time moved | `EngineDocument::take_layer_cost()` |
| `build` | Walking the styled tree into the display list | `EngineDocument::take_layer_cost()` |
| `native_paint` | The GPUI primitives: boxes, text, images | `Painter::last_frame_cost()` |
| `raster` | The CPU rasteriser: blur, clip paths, filters | `Painter::last_frame_cost()` |

The two engine layers come back from the engine; the two paint layers come back from the
painter. `HtmlDocument::stats()` joins them into one `LayerCost` under `frame`, so one
reading says how a frame was spent:

```rust
let stats = page.read(cx).stats(cx);
println!("{:?}", stats.frame);
```

The split is a seam, not a guess: the engine's `resolve` and `build` are timed where they
run, and the painter charges the raster time to `raster` and everything else in the same
walk to `native_paint`, so neither is counted twice.

## What the numbers are

Measured on an M-series Mac with `cargo bench -p sparklemotion --features document`, release build.
Criterion reports a confidence interval; the middle figure is the estimate.

| Benchmark | Time | Notes |
| --- | --- | --- |
| `initial_load/2000_nodes` | ~50 ms | Parse, cascade, layout and build of a 2,000-node page, from nothing |
| `hover/restyle_a_row` | ~336 µs | A restyle of one row in a 200-row list |
| `scroll/a_page` | ~1.3 ms | A scroll of a 400-line page, with the resolve and build that follow |
| `animation/transform_scale` | ~5.1 µs | One frame of a running transform animation |
| `pattern_lab/periodic_table_build` | ~182 µs | The display list of the periodic table: 118 clipped hexagons |
| `pattern_lab/periodic_table_hover` | ~695 µs | The same, with one hexagon hovered and scaled |
| `scroll_timeline_lab/across_the_whole_range` | ~2.3 ms | Eight scroll steps, each with 40 live `view(inline)` timelines |
| `layers/resolve` | ~71 µs | One resolve of the 2,000-node page |
| `layers/build_display_list` | ~1.4 ms | One display list build of the same page |

### On Linux

Measured on an x86_64 Linux machine (AMD Ryzen AI 9 HX 370, 24 threads, CachyOS) with the same command, release build. The engine work runs about 1.5 to 2 times slower than on the M-series Mac, so read the Mac table as the budget to hold and this one as the headroom:

| Benchmark | Time |
| --- | --- |
| `initial_load/2000_nodes` | ~56 ms |
| `hover/restyle_a_row` | ~525 µs |
| `scroll/a_page` | ~2.15 ms |
| `animation/transform_scale` | ~7.4 µs |
| `pattern_lab/periodic_table_build` | ~296 µs |
| `pattern_lab/periodic_table_hover` | ~1.0 ms |
| `scroll_timeline_lab/across_the_whole_range` | ~3.4 ms |
| `layers/resolve` | ~133 µs |
| `layers/build_display_list` | ~2.9 ms |

The CPU rasteriser, from `tests/raster_budget.rs` in release: a plain fill ~0.25 ms at 1x and ~1.0 ms at 2x; a clipped hexagon ~0.77 ms and ~3.1 ms; a blurred group ~4.4 ms and ~15 ms; a blurred backdrop ~6.4 ms and ~24 ms. The conclusions match the Mac: blur is the only effect near the budget, and it is over it at 2x. The dashed and dotted border rasters in `benches/raster.rs` cost 0.28 to 0.50 ms at 1x and 1.1 to 1.5 ms at 2x.

The allocation gates (`document_idle`, `document_alloc`, `paint_alloc`) run on Linux with cosmic-text and pass within the same budgets.

### Reading the table

- **A scroll is cheap.** The scroll path moves the offset in the spatial table and rebuilds
  the display list against it. It does not re-run the cascade or the layout, so a scroll of a
  400-line page costs about 1.3 ms rather than the 50 ms a full load costs.
- **A load is not a frame.** 50 ms for 2,000 nodes is the price of opening a page, not the
  price of a frame in it. It happens once.
- **The display list build dominates the engine.** For a 2,000-node page, the build is
  ~1.4 ms against the resolve's ~71 µs: twenty times as much. The build is where a page's
  size shows up, and the cascade is not.
- **The hover cost is a restyle, not a rebuild.** ~336 µs to restyle one row of a 200-row
  list, because the cascade only re-runs for the element that changed and its ancestors.
- **An animation is cheap.** ~5 µs to move the time, bind the keyframes and rebuild the
  display list of a card that is transforming. The cost of an animation is in the paint, not
  in the style.

## The allocation gates

Allocation is measured with [dhat](https://docs.rs/dhat), which replaces the global
allocator for the length of a test. Three tests are the gates:

| Test | What it holds | Measured | Budget |
| --- | --- | --- | --- |
| `tests/document_idle.rs` | An idle frame allocates nothing beyond an empty entity update | 0 bytes | 0 bytes |
| `tests/document_alloc.rs` | A hover restyle | ~70 KiB a frame | 256 KiB a frame |
| `tests/document_alloc.rs` | A scroll | ~27 KiB a frame | 128 KiB a frame |
| `tests/paint_alloc.rs` | Painting an unchanged display list allocates no new resources | — | One image copy |
The idle gate is the strict one: a frame that has nothing to do must not allocate at all. It
compares the frame against an entity update that does nothing, and requires them to cost the
same. The other two have a per-frame budget, because a frame that does work has to build
something.

These run in CI. A regression that makes a frame allocate more than its budget fails the
build.

## Profiling

### Where the time went

`cargo bench --bench document -- --profile-time 10` runs a benchmark for about ten seconds
with no analysis, which is what a sampling profiler wants:

```bash
cargo bench -p sparklemotion --features document --bench document -- \
    layers/build_display_list --profile-time 10
```

Then attach a profiler to the running process. [samply](https://github.com/rustdesk/samply)
is the quickest:

```bash
samply record -- cargo bench -p sparklemotion --features document --bench document -- \
    layers/build_display_list --profile-time 10
```

On macOS, Instruments' Time Profiler does the same thing and shows the Metal side too,
which `samply` does not. Both need a release build with symbols. The `bench` profile already
has `debug = 1` (line tables only), which is enough to name a line and cheap enough to
leave on.

### Where the memory went

dhat names the source of every allocation. A test that runs under it writes a report:

```bash
cargo test -p sparklemotion --all-features --test document_alloc
```

The report lands in `target/dhat/heaps/`. The gates use `Profiler::builder().testing()`,
which asserts instead of writing a file; drop `.testing()` to get the report.

### Reading a profile

The interesting question is always "which layer". Start at the layer split rather than at
the hottest function:

```rust
let stats = page.read(cx).stats(cx);
eprintln!("{:?}", stats.frame);
```

A frame that is over budget with a large `build` is a document that is too large or a
display list that is rebuilt too often. A frame that is over budget with a large `raster`
is a raster effect that is being redrawn every frame.

## The raster workloads

The rasteriser runs on the CPU, so an effect that has to be redrawn every frame is the one
that can miss the budget. These are the ones that do.

`tests/raster_budget.rs` measures the rasteriser directly, with a display list built by hand,
so the number is the rasteriser's own cost and not the window's paint. Each workload covers
a 600 × 400 CSS-pixel area — the size of a dialog — at a 16-pixel blur:

| Workload | At 1x | At 2x (Retina) | Over the 8.33 ms budget? |
| --- | --- | --- | --- |
| A plain fill | ~160 µs | ~750 µs | No |
| A `clip-path: polygon()` hexagon | ~0.9 ms | ~3.9 ms | No |
| A `filter: blur(16px)` group | ~4.5-6.9 ms (was ~10.3-11.7 ms) | ~18 ms | At 2x |
| A `backdrop-filter: blur(16px)` panel | ~6.8-9.4 ms (was ~14.5-17.4 ms) | ~38 ms | Borderline at 1x, yes at 2x |

The same four workloads are a criterion benchmark, `raster_effects_600x400` in `benches/raster.rs`, so a change can be compared against a saved baseline (`cargo bench -p sparklemotion --features raster-effects --bench raster -- raster_effects`). `tests/raster_budget.rs` and the benchmark build their display lists from one file, `tests/support/raster_workloads.rs`. A blurred element whose blur or content changes every frame cannot be cached, so each frame of such an animation costs one "blurred group" raster, and of a backdrop blur one "blurred backdrop" raster. On the M-series Mac, release: a plain fill 0.22 ms at 1x and 0.85 ms at 2x, a clipped hexagon 0.95 ms and 3.5 ms, a blurred group 4.0 ms and 14.5 ms, a blurred backdrop 7.1 ms and 25 ms. These move with the machine's load by 10 to 20 percent from run to run.

**Blur is the effect closest to the budget.** It was over it until the blur was reworked
(2026-12-08): the box passes divide by a multiply and a shift, the passes down the columns move
every column's running sum one row at a time in memory order, and the rows are cut into bands
that run on rayon's pool (a blur that started its own threads spent as long starting them as
blurring). The output is byte-identical to the first implementation, which a test keeps. The
backdrop input is reflected with its column map worked out once, and drawn straight into its
layer. The blur's scratch buffer is kept between blurs on each thread, and a raster's pixels
are swapped into GPUI's BGRA order as they are copied. These figures were taken on a heavily
loaded machine (load average 30 to 60), so idle numbers are lower; the ranges are across runs.

At 2x the blurs are still over the budget: a Retina raster has four times the pixels. Blurring
at a smaller copy, as Skia's GPU blur does, was tried and measured (2026-12-08) on the 1x group:
averaging the layer down by four took 0.75 ms, but drawing the blurred copy back up with
tiny-skia's bilinear filter took 3.1 ms, so the whole path cost 4.2 ms against 1.7 ms for the
full-size blur on the pool, and it moved `chrome/effects/backdrop-filter-root.html` past its
tolerance. It was taken out. Getting under the budget at 2x needs either a much faster
upscale than tiny-skia's or the blur off the CPU. The clip path is comfortably inside the
budget, because clipping a path is a mask rather than a convolution.

The pattern is that a raster effect is cached as long as the thing it applies to does not
move and its shape does not change. That is why the periodic table's hover is the
interesting case: hovering one hexagon scales it, and only the hovered one may be
re-rasterized. The rest of the 118 are cached.

**A blur cannot be cached while its content moves.** The cache key covers the content of the
part the effect applies to, so a blurred panel over animating content misses the cache every
frame. The cost is the figures above, every frame: 5-9 ms at 1x and 18-38 ms on a Retina display. Two things follow:

- A blurred panel over animating content is the workload that decides whether the fork
  phase runs. At 1x it now fits the budget with little to spare; at 2x it does not.
- A blur over content that does not move is cached, and costs nothing after the first frame.
  The periodic table's 118 hexagons are clipped rather than blurred, which is why it stays
  inside the budget.

### Other effects

| Effect | Behaviour |
| --- | --- |
| A `transform` that only moves an element by whole pixels | Drawn with GPUI primitives at the moved place, with no layer |
| Any other `transform` on an element | The element is rasterized, and the cache key covers the transform, so an animating transform misses the cache every frame. The cost is a layer of the element's size, not a convolution, so it stays inside the budget. |
| A `border-radius` with a shadow | Drawn with GPUI primitives where the radii are circular, rasterized where they are not |
| A `mix-blend-mode` | Needs its own layer, so the group is rasterized once and then cached |
| An `opacity` below 1 on a group of several primitives | The group is rasterized, so it is opaque as one image |

Run the measurement with:

```bash
cargo test -p sparklemotion --all-features --release --test raster_budget -- --nocapture
```

A debug build runs the convolution about a hundred times slower, so only a release build says
what a frame costs; the test prints the profile it ran under. The numbers move with the
machine, so the test asserts a runaway bound rather than the frame budget itself, and
`docs/performance.md` quotes the numbers from a release build.

## Optimizations

An optimization is applied when a profile shows the need, and the change is recorded with
the numbers before and after.

### Applied

- **The layer split.** The engine's `resolve` and `build` are timed where they run, and the
  painter charges the raster time to `raster` and everything else in the same walk to
  `native_paint`, so neither is counted twice. Before this, a profile said a frame was slow
  and not where. After it, the measurements above say the display list build dominates the
  engine, and that the rasteriser is the layer that misses the budget.
- **The scroll path does not touch the engine.** A scroll moves the offset in the spatial
  table and rebuilds the display list against it. It does not re-run the cascade or the
  layout, so a scroll of a 400-line page costs ~1.3 ms where a reload of the same page
  costs ~50 ms. This was already the design; the benchmark is what shows it.

### Considered and not applied

- **Splitting the glyph cache key.** WebRender splits a font key (the bytes) from a font
  instance key (the size, the variations, the synthetic bold and skew). The lookup hashes
  one small instance id instead of the size and variations of every run. The glyph cache
  lookup does not appear in a profile of any of the workloads here, so the split would be
  complexity without a measured gain.
- **The memory optimizations in the memory performance list.** None of them is needed: the
  allocation gates show that the idle frame allocates nothing and that the working frames
  allocate a bounded amount per frame.
- **Making the blur cheaper.** The blur is over the budget, so this is the obvious next
  step. It is not applied here because the fix depends on the answer to whether the fork
  phase runs, which is a decision about the project rather than a profile.

## Running the benchmarks

```bash
# Every benchmark.
cargo bench -p sparklemotion --features document

# One benchmark.
cargo bench -p sparklemotion --features document --bench document -- hover

# With the full statistics.
cargo bench -p sparklemotion --features document --bench document -- --verbose

# Comparing against a saved run.
cargo bench -p sparklemotion --features document --bench document -- --save-baseline before
cargo bench -p sparklemotion --features document --bench document -- --baseline before
```

Benchmarks only run in release builds. `cargo bench --workspace --all-features --no-run`
builds them without running them, which is what CI does: the numbers move on every machine
and every run, so CI checks that they build, not what they say.
