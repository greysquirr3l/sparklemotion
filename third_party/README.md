# Vendored Blitz and Parley

The Blitz crates Sparklemotion lays documents out with, and the Parley crates they lay the
text out with, patched in the tree. They are the crates.io releases, unpacked and edited, and
the workspace manifest points cargo at them:

```toml
[patch.crates-io]
blitz-dom = { path = "third_party/blitz-dom" }
stylo_taffy = { path = "third_party/stylo_taffy" }
parley = { path = "third_party/parley" }
parley_engine = { path = "third_party/parley_engine" }
```

## What is here, and where it came from

| Directory | Crate | Version | Upstream commit |
| --- | --- | --- | --- |
| `third_party/blitz-dom` | `blitz-dom` | 0.3.0-beta.4 | `92b11f1bd8ab7975411328b0406a95a09445b4e7` |
| `third_party/stylo_taffy` | `stylo_taffy` | 0.3.0-beta.4 | `92b11f1bd8ab7975411328b0406a95a09445b4e7` |
| `third_party/parley` | `parley` | 0.12.0 | 0.12.0 from crates.io |
| `third_party/parley_engine` | `parley_engine` | 0.12.0 | 0.12.0 from crates.io |

They are the published crates, unpacked from the cargo registry cache, with the commit the
publish came from in `.cargo_vcs_info.json`. The upstream is <https://github.com/DioxusLabs/blitz>
(`packages/blitz-dom` and `packages/stylo_taffy`) and <https://github.com/linebender/parley>
(`parley` and `parley_engine`). They are MIT OR Apache-2.0, as the published manifests say.

The `Cargo.toml.orig` manifest backups of the published crates are not in git: the
repository's `*.orig` rule keeps patch leftovers out, and nothing in the build reads them.
Everything else the crates ship is in the tree, including
`blitz-dom/assets/moz-bullet-font.otf`, which `blitz-dom` reads at build time with
`include_bytes!` and which the repository's font rule therefore has to except.

## The patch

The patches are the quirks-mode work for issue 6 and the font metrics work for issue 8, and
they are the only differences from the published crates:

- **`blitz-dom`**: a `QuirksMode` on the document (`DocumentConfig::quirks_mode`, default
  no-quirks), the stylist is built with the matching selector mode, and the layout gives the
  root and the body the minimum height the quirks standard asks for (§3.6 and §3.7).
- **`stylo_taffy`**: `TaffyStyloStyle::quirks_min_height`, which the layout sets and
  `CoreStyle::min_size` reads.

The rules are in `blitz-dom/src/layout/quirks.rs`, and they are described there.

- **`parley`**: the soft wrap opportunities around an inline box. The rule for the width of
  a table cell (§3.8) takes them away from the inline-level replaced elements of a cell whose
  width is automatic, so that the cell's min-content width is the sum of their widths rather
  than the largest of them. The rule is about the min-content width only: the line still wraps
  where it would otherwise. The flag is on the inline box (`InlineBox::no_soft_wrap`), because
  Parley's layout data is private and the rule is about one box at a time.
- **`parley_engine`**: Chrome's ascent adjustment for the Times, Helvetica and Courier
  families on macOS, in `parley_engine/src/chrome_ascent.rs`. Chrome adds
  `round(0.15 * (ascent + descent))` pixels to the font's rounded ascent, at the size the font
  is used at. The rule is per size, and a font file cannot carry it, because a font file's
  metrics scale linearly with the size, so the rule is applied where the metrics of a font are
  computed for a size: in `FontMetrics::from_font_instance`, which the strut of a line uses,
  and in the shaper, which the runs use. `chrome_ascent::raised_ascent_for` applies the same
  rule to a face the caller has the metrics of, which is how the engine gives a text control the
  line its text is drawn in.

On top of the upstream pull request, the patch carries one piece that is Sparklemotion's
own: `DocumentConfig::quirks_fills_viewport` (default `true`). The rules fill the viewport,
so they do not apply to a document laid out into a box of its own rather than into the
viewport, which is what Sparklemotion's `Sizing::ContentHeight` documents are. The upstream
pull request leaves the rules unconditional, because Blitz has no such sizing mode.

## Why it is here rather than upstream

Blitz computes the quirks mode in its parser and drops it: `blitz-html` has the mode on its
sink (`DocumentHtmlParser::quirks_mode`) and the mode never reaches the DOM or the layout.
The rules cannot be applied outside the layout engine either, because they are about the
*used* height of the root and the body, which no stylesheet can say. So the work is a patch
to Blitz, and this tree carries it until it is merged upstream. The rule for the width of a
table cell (§3.8) needs a patch to Parley as well: the soft wrap opportunities around a box
live in Parley's layout data, which Blitz cannot reach.

The upstream pull request is
<https://github.com/DioxusLabs/blitz/pull/2002>. When it merges, take the published crate
again, drop this directory and the `[patch.crates-io]` section, and move the pin forward.

## What a published Sparklemotion gets

The published crate depends on `blitz-dom` from crates.io, because a path dependency is
not published. The rules are a patch to Blitz, and the rule for the width of a table cell is
a patch to Parley, so the crate that ships cannot apply them: the `quirks-mode` feature that
turns them on is off by default, and a crate built against crates.io lays every document out by
the CSS rules alone. The rules are in the repository and in the tests, and they will be in the
crate on crates.io once the patches are merged upstream. That is the reason the patches are on
their way upstream rather than only here.

The check that keeps this true is `scripts/check-publishable.sh`: it builds the crate
from outside the workspace, where the `[patch.crates-io]` does not apply, so Blitz comes
from crates.io. CI runs it as the `publishable` job, and the release workflow runs it
before anything is uploaded.

## After a Blitz bump

1. Unpack the new `blitz-dom` and `stylo_taffy` into these directories (the cargo registry
   cache holds them after `cargo fetch`).
2. Apply the patch again: the rules are in `blitz-dom/src/layout/quirks.rs` and the four
   call sites the patch touches.
3. Unpack the new `parley` into `third_party/parley` and apply its patch again: the flag on
   the inline box and the two soft breaks in `parley/src/layout/data.rs`.
4. Move the pin in `crates/sparklemotion/Cargo.toml` and refresh `Cargo.lock`.
5. Run the engine's quirks tests (they pin Chrome's numbers) and the full suite.
6. Take the `quirks-mode` feature out: the published Blitz carries the rules, so the
   crate can apply them without a local patch, and the gate that kept the crate
   compiling against an unpatched Blitz has nothing left to guard. That release is
   0.1.2, and it is the one that ships the rules to the people who depend on the crate.
