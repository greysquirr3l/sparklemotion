# Spike: what stock GPUI can paint from a custom Element (T04)

Date: 2026-12-01. Toolchain: rustc/cargo 1.100.1. Machine: Apple M3 Pro, macOS 27.0.1,
built-in Retina display at 120 Hz, scale factor 2. gpui-pre `=0.3.15` (read from
`vendor/gpui-pre/gpui-pre-0.3.15` and the `gpui-pre-apple-0.3.15` registry crate).

Question: can the stacked architecture (blitz computes layout and a display list, stock GPUI
paints it from one custom `Element`, a CPU raster layer covers what GPUI cannot draw) work
without forking GPUI?

Answer: yes, with a narrow raster layer. See the Conclusion at the end.

## What was built

- `crates/sparklemotion/examples/spike_paint.rs` plus modules in `crates/sparklemotion/examples/spike_paint/`.
  `PaintSpike` implements `gpui::Element` directly (`request_layout` through
  `Window::request_measured_layout`, a hitbox registered in `prepaint`, painting in `paint`).
  It never calls `div()` to paint; a `div().opacity(0.5)` wrapper is used only to test opacity.
- Modes (`--mode`, `--seconds`): `gallery` (one cell per primitive), `leak`, `evict`, `static`
  (the 512x512 raster layer with three `RenderImage` lifecycles), `surface` (NV12
  `CVPixelBuffer`).
- `spike_paint/rss_probe.sh` samples `ps` RSS and `footprint` graphics memory every 5 s.
- Inter Regular (SIL OFL 1.1) is fetched by `scripts/fetch-fonts.sh` from the `cosmic-text` crate
  in the cargo registry into `crates/sparklemotion/examples/assets/`. It is gitignored by repo policy
  (fonts never enter git); only the OFL licence text, `Inter-LICENSE`, is tracked. The example
  reads the font at run time from `--font <path>`, else `SPARKLEMOTION_SPIKE_FONT`, else that default
  path. If the file is missing it prints `[glyphs] font not found at <path>; run
  scripts/fetch-fonts.sh`, skips the glyph cells and runs everything else.
- Dev-dependencies added to `crates/sparklemotion/Cargo.toml` (example only, all versions already in
  `Cargo.lock`, no new crates resolved, 7-day cooldown untouched): `image 0.25.10`
  (needed to build a `RenderImage` frame), `harfrust 0.12.0` and `read-fonts 0.41.0` (external
  shaping), and on macOS `objc2-core-foundation 0.3.2` and `objc2-core-video 0.3.2`
  (`CVPixelBuffer`). `unsafe` appears only in `surface.rs`, each block with a SAFETY comment.

Screenshot: `docs/spikes/gpui-paint-gallery.png`, taken with `screencapture -x -o -l <window id>`
so only the spike window is captured. I looked at it. Quads, per-corner radii, dashed border,
shadows, both gradients, patterns, path fill, dashed stroke, the rectangular mask, the raster
image, the surface, the rotated SVG, the layer and the opacity probe are all visible and
correct. Text is not (see Text).

## Per-primitive findings (all from public `Window` API)

| Primitive | Result | Evidence |
| --- | --- | --- |
| `paint_quad` | Solid or gradient fill, per-corner circular radii, per-side border widths, one border colour for all sides, solid or dashed. | `PaintQuad` in `window.rs`; gallery cells 0, 1. |
| `paint_drop_shadows`, `paint_inset_shadows` | Any number of shadows with offset, blur, spread, colour; inset supported. Blur and spread are done in the shader. | Gallery cell 2: three drop shadows and one inset on one box. |
| `Background` | Solid, two-stop linear gradient (angle, optional Oklab), `pattern_slash`, `checkerboard`. `Background.colors` is `[LinearColorStop; 2]`, `BackgroundTag` has four variants, and the fields are `pub(crate)`. Multi-stop, radial, conic and repeating gradients cannot be expressed. | `color.rs` lines 740-960; cells 3, 4, 5. |
| `paint_path` | CPU-tessellated (lyon) fill or stroke, takes a `Background`, so a path can carry a two-stop gradient. `PathBuilder` has `transform`, `rotate`, `scale`, `dash_array`, `arc_to`. Transforms are applied to geometry before tessellation. | Cells 6, 7. |
| `with_content_mask` | Rectangular only. `ContentMask` holds one `Bounds`. Its own docs say only rectangles are supported. | Cell 8: a circle path under a mask is cut by a straight edge. |
| Rounded clip | Only `paint_image` takes `corner_radii`, which rounds that one image. Nothing rounds the clip for other primitives. | `window.rs` `paint_image`; raster cell uses 24 px radii. |
| Opacity | `Window::with_element_opacity` and `element_opacity` are `pub(crate)`. The public route is `Styled::opacity` on a `div`. It multiplies each primitive's alpha, so it is per-primitive, not group opacity. | Cell 15: two opaque quads under `div().opacity(0.5)`; the overlap is visible in the screenshot, which group opacity would hide. |
| Transforms | `TransformationMatrix` is a public type, but only `MonochromeSprite` and `SubpixelSprite` carry one. Quads, shadows, paths, images, surfaces do not. The one public painter that accepts a matrix is `paint_svg`. `paint_glyph` hard-codes `unit()`. | `scene.rs`; cell 11 rotates an SVG. |
| Filters, backdrop-filter, blend modes, masks | No API. The scene primitive list is Shadow, Quad, Path, Underline, MonochromeSprite, SubpixelSprite, PolychromeSprite, Surface, NativeView. Blending is fixed alpha-over. A shader cannot read what is already drawn, so backdrop-filter has no native path at all. | `scene.rs` `Primitive` enum; grep for blend and filter finds nothing in the scene. |
| `paint_layer` | Public. Orders later primitives above earlier layers. It is not an offscreen group. | Cell 13. |
| `paint_image` | BGRA `RenderImage`, rounded corners, grayscale flag, element opacity. Needs an atlas lifecycle (next section). | Raster modes. |
| `paint_surface` | macOS and iOS only. Works, but only for NV12 (see Surface). | Cell 10, surface mode. |
| Hitbox | `window.insert_hitbox` in `prepaint`, `Hitbox::is_hovered` in `paint`, both public. Not exercised with a mouse here (no pointer in a non-interactive shell). | `element.rs`; cell 14. |
| `request_measured_layout` | Works from a custom element; the element fills its parent. | `element.rs`. |

## Raster layer and the sprite atlas

The layer renders five moving shapes into a 512x512 BGRA buffer on the CPU, runs a separable
box blur (radius 9, four passes counting the transposes), and draws it with `paint_image` over
an `Arc<RenderImage>`.

### What the source says

- `RenderImage::new` takes its `ImageId` from a global counter. The pixel data is private and
  immutable. There is no way to change the pixels of an existing image.
- `paint_image` asks the window's sprite atlas for a tile keyed by `(image_id, frame_index)`
  and uploads the pixels on a miss (`AtlasState::get_or_insert_with`).
- Nothing evicts. `RenderImage` has no `Drop` impl, the atlas has no LRU, and the only removal
  is `Window::drop_image` (or `App::drop_image` for every window), which the caller must invoke.
  `MetalAtlas::remove` frees a whole 1024x1024 texture once its last tile goes.
- A 512x512 BGRA tile is 1 MiB, so one 1024x1024 atlas texture (4 MiB) holds four of them.
- Consequence: an animated buffer needs a new `RenderImage` each frame, and a "reuse one image
  id" strategy cannot animate, because the atlas keeps the first upload for that key.

### Measurement

Release build, 60 s per run, 120 Hz display, scale 2, window 1060x760 logical. `graphics` is
the `IOAccelerator (graphics)` line of `footprint -p`, which is where the Metal atlas
textures show up. RSS is `ps -o rss=`.

| Strategy | Images created | Dropped | RSS start / end | Graphics memory start / end |
| --- | --- | --- | --- | --- |
| `static`: one image repainted (control, does not animate) | 1 | 0 | 96 / 79 MB | 11 MB / 11 MB |
| `evict`: new image per frame, previous passed to `drop_image` | 7093 | 7092 | 101 / 90 MB | 14 MB / 14 MB |
| `leak`: new image per frame, never dropped | 7054 | 0 | 198 / 1336 MB | 124 MB / 6944 MB |
| `surface`: one NV12 `CVPixelBuffer` rewritten in place | 0 | 0 | 94 / 86 MB | 5.5 MB / 5.5 MB |

Reading the numbers:

- `leak` grows graphics memory by about 0.99 MB per frame, linearly (737, 1354, 1971, 2583 MB
  at 5 s steps), which is one 1 MiB tile per frame. After 60 s it holds 6.9 GB for an image
  the user sees one frame of. Production would hit this in minutes.
- RSS hides the leak on macOS. It swung between 268 MB and 1822 MB in that run, because the OS
  compresses the shared-storage textures. Use footprint or Instruments, not RSS, to judge GPU
  atlas growth.
- `evict` is flat. The 1 MB-per-frame upload still happens (7.4 GB of pixels produced over the
  run) but nothing accumulates.
- Per-frame churn is therefore real (the GPU-15 pattern): an allocation of 1 MiB, an atlas
  insert and a texture upload for every changed frame. The raster layer must build a new image
  only when its content changes, key a cache by content, and call `drop_image` for each image
  it replaces. A static effect (a fixed blur, a mask) costs one upload, as in `static`.
- Hazard noted, not reproduced: `drop_image` takes effect immediately in the atlas while the
  previous frame may still be in flight on the GPU. `MetalAtlas::metal_texture` returns `None`
  for a removed texture and the renderer skips those sprites, so the worst case is a missing
  sprite for one frame, not a crash. I saw no flicker in the screenshot but did not test for it.
- Frames did not always run the full 60 s. In several attempts the display link stopped
  delivering frames after 2 to 32 s (the process kept running, the watchdog then printed the
  report). I did not find the cause; the machine was in use. The four rows above are runs
  where frames arrived for the whole minute (`frames_per_second` in the output shows about 120
  per second throughout). Earlier partial runs agree with them: `leak` showed 183 to 203 MB of
  graphics memory after about 190 frames, `evict` stayed at 9 to 14 MB.

### Surface

`Window::paint_surface(bounds, CFRetained<CVPixelBuffer>)` renders. A buffer created with
`CVPixelBufferCreate`, format `420f` (`kCVPixelFormatType_420YpCbCr8BiPlanarFullRange`) and an
IOSurface properties dictionary shows correctly in the screenshot (cell 10), and memory is
flat because the same buffer is rewritten each frame.

Limits found in `gpui-pre-apple/src/metal_renderer.rs` `draw_surfaces`:

- The renderer `ensure!`s the pixel format is exactly NV12 full range and returns an error
  otherwise. BGRA surfaces are rejected.
- So the "zero-copy" path is not zero-copy for RGBA content. The spike converts BGRA to NV12 on
  the CPU (about 1.5 bytes per pixel written), loses alpha, halves chroma resolution, and the
  surface has square corners (no radii, no opacity field on `PaintSurface`).
- It is the right tool for video or for content a GPU already produces as NV12. It is not a
  general way to hand the raster layer's RGBA output to GPUI. `paint_image` stays the portable
  path, and it is the only one on Linux and Windows.

## Text from externally shaped glyph runs

What the API allows (read from source, not exercised end to end here):

- `GlyphId(pub u32)` and `FontId(pub usize)` are public tuple structs, so they can be built
  from any number. `Window::paint_glyph(origin, font_id, glyph_id, size, color)` is public. The
  origin is the baseline. The position is quantised to subpixel variants and the glyph is
  rasterised by the platform text system into the sprite atlas.
- A usable `FontId` has to come from the platform table: `TextSystem::add_fonts(Vec<Cow<[u8]>>)`
  then `resolve_font(&font("Family"))`. A `FontId` built by hand is an index into that table.
  So fonts shaped by blitz/Parley must also be registered with GPUI from the same bytes, by
  family name. Fonts that Parley finds on the system are not in GPUI's table unless added.
- The spike shapes "Hamburgefonstiv fi 0123" with harfrust 0.12 (Parley's shaper) and gets
  glyph ids 161, 504, 752, ... with pen positions in font units scaled by size over
  units-per-em. This code is in `spike_paint/glyphs.rs`.

What I could not verify: whether those ids paint the same glyphs in GPUI. In this shell no text
renders at all. Stock `examples/hello.rs` (a `div` with text) also draws none in a window-only
capture, `TextSystem::all_font_names()` returned an empty list (even system fonts), and
GPUI's own `shape_line` returned glyph id 1 for every character with `resolve_font` giving
`FontId(1)`. The cause was not an environment limit: the workspace did not enable the `font-kit`
feature on `gpui-pre-platform`, so `MacPlatform::new` installed `NoopTextSystem` (no-op
`add_fonts`, empty `all_font_names`, `FontId(1)` for everything). The same run in a normal
terminal gave the same result (`has_inter=false count=0`). The T04 glyph check was therefore
invalid, and the printed `ids_agree=false` is not evidence about the approach. The workspace now
enables `font-kit`; the check has not been re-run since and must be. To check, run
`cargo run --release -p sparklemotion --example spike_paint -- --mode gallery --seconds 5` in a normal
terminal and read the `[glyphs]` lines (`ids_agree`, `max_pos_delta_px`); the gallery's labels
and the headline in cell 12 should also appear.

Expected trouble spots to test then: ligatures and kerning applied by CoreText but not by the
external shaper (the headline contains "fi" for that reason), variable-font axes (not
reachable from `add_fonts`), and colour glyphs (`paint_emoji` is a separate path).

## Frame timing

`paint` is wall time inside the element's paint, including CPU image generation and the atlas
upload. `interval` is time between paints. GPU execution time was not measured. Scale 2x on a
120 Hz panel is the only configuration I could test; there is no 1x display here, so 1x is
untested and no claim is made about it.

| Run (60 s, release) | Frames | paint p50 / p95 / p99 / max (ms) | interval p50 / p95 (ms) |
| --- | --- | --- | --- |
| static | 7154 | 0.002 / 0.003 / 0.004 / 2.1 | 8.33 / 8.66 |
| evict | 7093 | 2.42 / 4.08 / 5.15 / 5.6 | 8.33 / 8.64 |
| leak | 7054 | 1.99 / 2.83 / 4.64 / 8.8 | 8.33 / 8.64 |
| surface | 7166 | 2.13 / 3.14 / 4.29 / 5.6 | 8.33 / 8.53 |
| gallery (8 s, shorter run) | 887 | 2.32 / 4.77 / 6.23 / 14.0 | 8.33 / 8.54 |

Reading: a full 512x512 CPU blur plus upload costs about 2 ms of CPU per frame on an M3 Pro,
inside the 8.33 ms budget at 120 Hz. The interval stays at the display period, so no dropped
frames from CPU work. The first frame of each run takes up to about 840 ms (window and atlas setup).
Instruments and samply were not used.

## Not verified

- Text through `paint_glyph` (above).
- Hit testing with a real pointer.
- 1x scale factor.
- GPU time per frame; behaviour on Linux and Windows (the non-macOS surface stub compiles in
  principle but was not built for those targets).
- The `drop_image` in-flight hazard (no flicker seen, not stress tested).

## Conclusion

**GO** for the stacked, no-fork architecture, with the limits below.

The GO is conditional on one check the user must run. Text painting from externally shaped
glyph ids is unproven: the earlier check ran against `NoopTextSystem` (the `font-kit` feature
was missing) and is invalid, so it must be re-run now that `font-kit` is enabled. The check is
`cargo run --release -p sparklemotion --example spike_paint -- --mode gallery --seconds 5` in a normal
terminal, reading the `[glyphs]` lines (`ids_agree`, `max_pos_delta_px`). T09 (paint-native)
must not build on external glyph ids until it passes; if it fails, text goes through GPUI's own
`shape_line`. This check has not passed yet (it has not been valid yet).

Stock GPUI draws, from a custom `Element` and public API, everything the common CSS box model
needs: backgrounds, per-corner radii, borders, multi-layer and inset shadows, two-stop linear
gradients, paths, images and (on macOS) NV12 surfaces. The rest has to go to the raster layer.
The raster layer works through `paint_image`: 2 ms CPU per 512x512 changed frame at 120 Hz.
Its one trap is the atlas, which never evicts; the layer must cache by content and call
`drop_image` for each replaced image. Measured: 0.99 MB of graphics memory leaked per frame
without it, none with it.

No evidence found that would force a GPUI fork. The fork fast path (T25) stays optional and
should only be revisited for what the table marks "none", if the raster layer proves too slow.

| CSS paint feature | Native GPUI | Raster layer | Notes |
| --- | --- | --- | --- |
| background colour, border, border-radius | Yes (`paint_quad`) | Per-side border colours, dotted, double, groove, border-image, elliptical radii | One border colour, circular radii only. |
| box-shadow (multi-layer, inset, spread, blur) | Yes | text-shadow, drop-shadow() | Shadow primitives, shader blur. |
| linear-gradient, two stops (sRGB or Oklab) | Yes | | `ColorSpace::Oklab` supported. |
| linear-gradient with 3+ stops, radial, conic, repeating | No | Yes | `Background` holds two stops and four tags. Stacked quads might emulate a few stops (not tried). |
| border-radius clip of children (overflow: hidden) | Image only (`paint_image` radii) | Yes | `with_content_mask` is a rectangle. |
| clip-path, path clip | No | Yes | Paths can be filled, not used as masks. |
| opacity (single element) | Yes (`div().opacity`) | | Per-primitive. |
| opacity on a group with overlaps | No | Yes | Render the group to a buffer, paint with opacity. |
| filter (blur, brightness, ...) | No | Yes | 2 ms per 512x512 blur on CPU. |
| backdrop-filter | No | Only if the backdrop is also rasterised by us | A shader cannot read the framebuffer. Window materials are a separate window-level feature (T18). |
| mix-blend-mode, background-blend-mode | No | Yes, inside a raster group only | Fixed alpha-over blending. |
| mask-image | No | Yes | |
| transform on a subtree (2D or 3D) | No | Yes | Only sprites and SVG carry a matrix. Vector paths can be transformed on the CPU. |
| text from external glyph runs | API exists (`paint_glyph`, `FontId`, `GlyphId` public) | Fallback: draw text into a raster buffer | Not verified end to end (see Text). Fonts must be registered with `add_fonts`. |
| images | Yes (`paint_image`) | | Needs `drop_image` bookkeeping. |
| surfaces (video, GPU content) | macOS and iOS only, NV12 only | `paint_image` elsewhere | Not zero-copy for RGBA. |
| native views | `PaintNativeView` primitive exists | | Not tested here; relevant to T17. |
