# Changelog

All notable changes to Sparklemotion are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project
follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

The library is published to crates.io as `sparklemotion` and the macros as
`sparklemotion_macros`. Both are versioned together, because the library
depends on the macro crate: a release of one is a release of both.

## Unreleased

## 0.1.0 - 2026-12-15

The first release. Two crates, published together.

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

### Notes

- The GPUI family is pinned to `gpui-pre` 0.3.15. The pin is exact because
  the `gpui-pre` crates pin each other; `docs/dependency-pins.md` has the
  policy and what may move it.
- `sparklemotion_conformance` is not published. It is the reftest harness,
  and it holds the fixtures and the Chrome reference images.
