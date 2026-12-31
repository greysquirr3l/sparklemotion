# Changelog

All notable changes to Sparklemotion are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project
follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

The library is published to crates.io as `sparklemotion` and the macros as
`sparklemotion_macros`. Both are versioned together, because the library
depends on the macro crate: a release of one is a release of both.

## Unreleased

## 0.1.4 - 2026-12-31

A window opens on Linux, a page scrolls only as far as the content it shows,
buttons, dashed borders and text decorations are drawn as Chrome draws them,
and a document in quirks mode follows more of the quirks standard. The
library's API is unchanged, apart from one new feature that is off by default.

### Added

- Every program that opens a window sets an application id and a title. The
  app id goes in `WindowOptions` and the title is set on the window itself.
  On Wayland the app id is the toplevel `app_id`, which the compositor
  reports as the window's class (Hyprland shows it as `class:`), so a window
  rule can match one program. Each example carries an app id of its own.
- A build script stamps the package with the revision it was built from: the
  short hash of the commit, `-dirty` when the tree had uncommitted changes,
  and `unknown` outside a git checkout. An example prints the stamp when it
  starts, so it says which build it is.
- More of quirks mode. Like the rules 0.1.1 brought, these are behind the
  `quirks-mode` feature, which is off by default and needs the patched crates
  in `third_party/`, so a crate built against crates.io does not have them.
  - Chrome's own user-agent sheet for quirks-mode documents: the margins of an
    aligned image, what a table does not inherit, the border box of a text
    field, the margin under a form, and where a list's marker is drawn.
  - A length without a unit is read as pixels, and a colour without its hash
    as a colour.
  - A table cell's `height` is its border box.
  - A percentage height resolves against the nearest ancestor with a definite
    height, and against the viewport when there is none.
  - A table cell with an automatic width is at least as wide as the images in
    it side by side.
  - A table with no colour of its own takes the colour of the body.
- The `chrome-font-metrics` feature, off by default. Chrome makes Times,
  Helvetica and Courier taller than their fonts say on macOS, by an amount
  that depends on the size, and the feature applies that rule at every size.
  It needs the patched Parley in `third_party/`; without it the engine keeps
  the raised copies of the fonts, which are exact at 16px and up to 1px short
  at some other sizes.

### Fixed

- The document could be scrolled to content that a box inside it clips. The
  scroll range came from the area every descendant covers, whatever clips it
  on the way, so a tall list in a scroller of its own made the whole page
  slide by the height of the list. A box that clips its content, or scrolls
  it, now adds its own border box to the range of the containers around it and
  nothing more. A positioned box whose containing block is outside the clip
  still counts. The same holds for a scroller inside another (issue 19).
- An element that a `translate` or a `transform` only moves, by whole pixels,
  was drawn by the raster layer, whose text has coarser edges and none of the
  smoothing macOS gives glyphs. GPUI now draws it at the moved place, like the
  content around it, and it no longer needs a layer. Any other transform still
  goes through the raster layer (issue 18).
- A stylesheet inside every limit could keep the cascade busy for minutes:
  rules with `:first-child`, `:last-child`, `:only-child` or `:has()` over a
  long list, or descendant selectors in a deep tree, were hardly charged by
  `Limits::max_selector_work`. Each rule is now also charged for the elements
  that carry the name it ends in, and a document over the limit is refused
  before the cascade runs. A page that was inside the limit and has thousands
  of such matches can be refused now; raise the limit for content you trust.
- A button was wider and taller than Chrome's by its padding and its border.
  Buttons and the button-like inputs now have `box-sizing: border-box`, as
  they do in Chrome's user-agent sheet.
- The dashes and dots of a border sat up to half a pixel off Chrome's. The
  pattern is now fitted to the length of the border's centre line the way
  Chrome fits it, and follows the curve of a rounded corner.
- A `text-decoration` on the body, or on any block above the text, was lost.
  It now reaches the text of its descendants, and stops at an out-of-flow box.
- An app built from this workspace started on Linux, printed that GPUI would
  draw no text, and sat with no window at all. `gpui-pre-platform` declares
  its Linux backend with default features off, so gpui-pre-linux's own
  defaults, the wayland and the x11 backends, were dropped with them, and the
  workspace enabled only `font-kit`, which forwards to macOS and does nothing
  on Linux. The workspace manifest now enables `wayland`, which brings the
  backend and, through `gpui_wgpu`, the Linux text system. The tests are
  unaffected: they render through `gpui_platform::current_headless_renderer`,
  which is a wgpu path and never touches a display.
- Cargo skips an example whose required features are off and leaves the binary
  it built earlier in place, so a program built from an older tree kept
  running and answered for the current source. `scripts/build-examples.sh`
  removes the old binaries first and builds from the workspace, where the
  conformance crate turns the `document` feature on, with every feature, so a
  missing binary means it was not built rather than that it is out of date.
- A modal dialog ignored every pointer. The top-layer backdrop carried
  the same z-index as its dialog and was inserted after it, so Blitz's
  hit test resolved every point over the dialog to the backdrop. The
  backdrop now sits one z-index below its dialog, so the dialog takes
  the hits and paints above the backdrop, and the backdrop still blocks
  the page beneath.
- A text control on macOS was shorter than the line its text is drawn in.
  Chrome raises the ascent of the Times, Helvetica and Courier families
  there, and the patched Parley engine raised the text's ascent the same
  way, but the engine worked the line a control is given out of the font's
  own metrics, so the control's box stopped short of the line and the text
  beside it rode lower than it does in Chrome. The engine raises the ascent
  the same way now, so the control's content box is the line its text is
  drawn in, and the `lh` unit resolves against that line.

### Changed

- `serde` moves to 1.0.230 in the library and the conformance crate.
  1.0.229 was yanked on 2026-12-08 and 1.0.230 is now past the cooldown,
  which is the move `docs/dependency-pins.md` asked for.
- `prettyplease` moves to 0.3 in the macro crate's dev-dependencies. It
  prints a syn 3 file, so the snapshot tests parse the expansion with syn 3
  (a `syn3` dev-dependency) and hand that file over; the macro crate itself
  still parses with syn 2. The checked-in snapshots are unchanged.
- The rest of `Cargo.lock` moved with them: 52 packages changed version,
  `zocket` is new in the tree, and `roxmltree` is down to one copy. None
  of the pinned crates moved.
- `libc` moves to 0.2.192 and `trybuild` to 1.0.128, and `swash` now uses
  the tree's `skrifa` 0.44.
- CI installs `cargo-deny` through `taiki-e/install-action` 2.91.7, and
  CodeQL runs `github/codeql-action/init` and
  `github/codeql-action/analyze` 4.39.7. Dependabot moves those two together.
- The documentation site moves to Astro 7.5.2, `sharp` 0.35.6 and TypeScript
  7.1.2, with `@astrojs/starlight` 0.43.3 and `@fontsource/inter` 5.3.2 at
  their current releases. `astro check` refuses TypeScript 7, so `pnpm check`
  runs `tsc --noEmit --runExternalCode` and `@astrojs/ts-content-mapper`
  teaches `tsc` to read `.astro` files; `@astrojs/check` is no longer a
  dependency of the site.
- `zbus` moves to 5.19.1 and 6.9.0. RUSTSEC-2026-0724 says a message
  with an unknown header field can cut a program off from D-Bus, and both
  copies of `zbus` in the tree were affected. Both releases carry the fix,
  and both are younger than the seven days the dependency cooldown keeps,
  so they were taken with the cooldown set aside for them. The audit is in
  `docs/dependency-pins.md`.
- `zbus` then moves to 5.19.2 and 6.10.0, and `zvariant` to 5.15.2, for
  RUSTSEC-2026-0740 and RUSTSEC-2026-0741: one D-Bus message could use up a
  program's memory, cut it off from the bus or make it panic. These were
  taken inside the cooldown too, with the companion crates held to the
  lowest versions the fixes accept.
- The documentation site takes `domutils` 4.1.2 through a pnpm override. The
  six advisories against earlier versions, two of them high, are about deeply
  nested or wide documents, and nothing upstream asks for the fixed version
  yet. The library does not use it.

### Notes

- The `stylo`, `usvg`, `resvg`, `skrifa` and `parley` pins did not move,
  and neither did the Blitz family. Each is pinned to the version another
  crate in the tree uses, and a bump on its own does not compile: `gpui-pre`
  0.3.15 links `usvg` 0.49, so a direct `usvg` 0.51 puts two copies in the
  graph and the types stop matching. The three Dependabot pull requests for
  them are closed with that reasoning.
- `swash` stays on 0.2.10. 0.2.11 asks for `skrifa` 0.50 and `read-fonts`
  0.47, which would put a third copy of each in the tree.

## 0.1.3 - 2026-12-17

A document with a malformed URL inside foreign content now loads.

### Fixed

- The pre-parse scan did not keep the stack of open elements the parser
  keeps, so it read a tag in the wrong place. A document whose malformed
  URL sat inside a raw-text element inside `svg` or `math` slipped past
  the scan, and the engine reported that the parser panicked instead of
  loading the document. The scan now keeps the stack, with the namespace
  each element is in, and refuses the URL the parser builds. The document
  loads, with the URL reported as unresolvable.

## 0.1.2 - 2026-12-17

Dependency updates. The library's API and behaviour are unchanged.

### Changed

- `trybuild` moves to 1.0.127 in the library's dev-dependencies, and the
  conformance crate's `sha2` to 0.11.3. Neither is in the library's
  dependency graph.
- CI installs `cargo-deny` through `taiki-e/install-action` 2.90.19.

### Notes

- The `stylo`, `usvg` and `resvg` pins did not move. Each is pinned to the
  version another crate in the tree uses, and a bump on its own does not
  compile. `docs/dependency-pins.md` has the reasoning.

## 0.1.1 - 2026-12-17

The first release on crates.io. Two crates, published together.

### Added

- **`sparklemotion`** — desktop UI for Rust, from HTML and CSS, painted by
  GPUI, in two modes that can be mixed in one window.
  - **Native mode.** The `html!` and `html_document!` macros write GPUI
    elements in HTML-like syntax and lower to GPUI's builder calls at compile
    time. There is no virtual DOM, no CSS runtime and no method registry, so
    the compiler decides whether every call is valid.
  - **Document mode.** Real HTML and real CSS, laid out by a Rust engine
    (Blitz's DOM and layout, Stylo's cascade, Parley's text) and painted by
    GPUI. A document is a GPUI element, so it sits beside native elements in
    the same frame, and it can hold a live GPUI view in a slot that CSS lays
    out.
- **`sparklemotion_macros`** — the procedural macros behind the `html!` and
  `html_document!` syntax.
- An untrusted-content model: no script engine, no network access unless the
  host grants it, a loader allowlist, canonicalised paths, and resource
  limits that return typed errors naming the limit that was crossed.
  `docs/security.md` has the whole model and what it does not cover.
- **Quirks-mode layout.** A document with no doctype, or with a doctype from
  before HTML 4, is laid out the way the quirks standard lays it out: the
  `html` element fills the viewport, and the `body` element fills the `html`
  element. The mode is read off the doctype the way the HTML parser reads
  it, and `EngineDocument::quirks_mode` reports it.
  - The rules are behind the **`quirks-mode` feature, which is off by
    default**. They are a patch to Blitz (see `third_party/README.md`), and
    crates.io does not carry that patch, so a crate built against crates.io's
    Blitz lays every document out by the CSS rules alone. Every build in this
    repository patches Blitz, so it turns the rules on.
- **`ResourceUrl::file_path`** — the file a `file:` URL names, as a path.

### Fixed

- The pre-parse scan counted a doctype as a node, and a text run that the
  parser merges into the text node before it as a node of its own. A document
  that put a doctype after its content, or an end tag the parser ignores
  between two runs of text, was refused at limits the parser would have
  accepted.

### Notes

- The GPUI family is pinned to `gpui-pre` 0.3.15. The pin is exact because
  the `gpui-pre` crates pin each other; `docs/dependency-pins.md` has the
  policy and what may move it.
- `sparklemotion_conformance` is not published. It is the reftest harness,
  and it holds the fixtures and the Chrome reference images.
- `0.1.0` was tagged but never uploaded: the release run failed before the
  upload, so `0.1.1` is the first version on crates.io.
