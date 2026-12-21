# Changelog

All notable changes to Sparklemotion are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project
follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

The library is published to crates.io as `sparklemotion` and the macros as
`sparklemotion_macros`. Both are versioned together, because the library
depends on the macro crate: a release of one is a release of both.

## Unreleased

Dependency updates. The library's API and behaviour are unchanged.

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
- CI installs `cargo-deny` through `taiki-e/install-action` 2.91.1, and
  CodeQL runs `github/codeql-action/init` and
  `github/codeql-action/analyze` 4.39.6.
- The documentation site moves to Astro 7.5.2, `sharp` 0.35.6 and TypeScript
  7.1.2, with `@astrojs/starlight` 0.43.3 and `@fontsource/inter` 5.3.2 at
  their current releases. `astro check` refuses TypeScript 7, so `pnpm check`
  runs `tsc --noEmit --runExternalCode` and `@astrojs/ts-content-mapper`
  teaches `tsc` to read `.astro` files; `@astrojs/check` is no longer a
  dependency of the site.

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
