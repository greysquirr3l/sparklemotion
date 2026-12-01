# Security policy

## Reporting a vulnerability

Use GitHub private vulnerability reporting on this repository (Security tab,
"Report a vulnerability"). Don't open a public issue for a security problem.
Expect an acknowledgement within a few days.

Only the latest release and `main` get fixes while the crate is pre-1.0.

## Untrusted-content model

ohmy is meant to render HTML and CSS documents that may come from untrusted
sources, and to treat every document as hostile input. `docs/security.md` has the
threat model, every limit with its default and reason, the measured cost of hostile
documents, and what is not covered. This section keeps the enforced items and the
planned ones apart.

### Enforced now

- No script engine. No crate in the workspace depends on a JavaScript engine, and
  blitz-dom is built without a script runtime. `<script>` content, `<script src>`,
  inline event handler attributes and `javascript:` URLs are inert: a script source is
  never requested and a script URL is refused before any loader sees it. Tested in
  `engine/tests/hardening/scripts.rs`.
- Network access is off. A document can't fetch anything on its own: `http`, `https`,
  `ftp`, `ws` and `wss` URLs fail with `LoadError::NetworkDisabled`, and there is no
  network loader. Stylesheets, images, fonts and iframe sources load only through a
  `ResourceLoader` the host supplies, or from a `data:` URL under 64 KiB.
- Loader allowlist. The provided loaders are `FileLoader` (one canonicalised
  directory), `EmbeddedLoader` (bytes compiled into the program) and `ChainLoader`. A
  document with no loader loads nothing and the failure is reported.
- Path canonicalisation. `FileLoader` canonicalises its root and every requested path
  (resolving `..`, symlinks and percent-encoded separators) and compares canonical
  paths. Anything outside the root is `LoadError::OutsideRoot`, which names only the
  requested URL. A FIFO or device inside the root is refused without being opened for
  blocking (`metadata` first, then `O_NONBLOCK | O_NOFOLLOW`). One race remains: a local
  process that can rewrite files or directories inside the served directory while a load
  is in flight.
- Resource limits, on by default (`Limits::default()`): HTML bytes, DOM depth (128, safe on a
  1 MiB release-build stack), node count (20 000), attributes per element, stylesheet bytes, inline style bytes, selector
  complexity, `@import` depth, table columns per row, decoded image pixels (per image
  and per document), font bytes, resource bytes (per resource and per document),
  requests per document, `data:` URL bytes, and CSS nesting and rule count. A crossing
  returns a typed error naming the limit. Document limits are checked before the parse
  and again on the finished tree. These bound sizes and counts, not CPU time, and image
  formats other than PNG, GIF, JPEG, WebP and BMP are only held to the byte limits. SVG
  is not decoded at all (blitz-dom is built without its `svg` feature): usvg reads any local
  file named by an SVG `<image href>` and blocks on a FIFO, and Blitz has no hook to stop
  it. SVG images and inline `<svg>` draw nothing. See `docs/security.md`.
- Graceful degradation in the engine adapter: a missing or refused resource leaves an
  empty box or a fallback font, a CSS parse error drops the rule, and each failure is
  kept once in a typed, capped error list (`EngineDocument::take_resource_errors`).
  Corrupt images and fonts whose header is broken are reported. URLs Blitz cannot
  resolve, `@import` rules with no target and numbers too large for float layout are cut
  out or clamped before Blitz sees them. A panic inside Blitz, Stylo, Taffy or Parley that
  gets past those is caught and reported as `EngineError::EnginePanic`, and the document is
  marked poisoned. This does not cover a stack overflow (which aborts), a host built with
  `panic = "abort"`, or the stderr message of the default panic hook.
- The manifest denies these lints for all three crates (each crate sets
  `[lints] workspace = true`): rustc `warnings`, and clippy `unwrap_used`,
  `expect_used`, `panic`, `indexing_slicing`, `cast_ptr_alignment` and the
  `suspicious` group. CI runs `cargo l --locked`, which is clippy over all
  targets and features. The denies cover tests and examples as well as library
  code. They are lint checks, not proof that no code path can fail.
- The `html!` macro runs at compile time on source the application author
  wrote. It isn't a boundary for untrusted input.
- Supply-chain checks run in CI. See below.

### Planned (T07, not yet implemented)

What T07 did not finish. T27 closes this section.

- Two CSS shim limits, `max_css_input_bytes` and `max_css_rewrites`, are defined in
  `Limits` but nothing reads them until the CSS shim (T17) lands.
- CPU time. A document under every limit can still cost seconds, and a few selector
  shapes cost minutes on the calling thread: sibling combinators over 5 000 siblings
  took 13 s and over 10 000 took 117 s in a release build, and the cascade cannot be
  interrupted. Hosts must load untrusted documents on a worker thread with at least a
  1 MiB stack (8 MiB for debug builds) and, for fully hostile input, in a separate process
  they can kill. There is no timeout or work budget; T27 owns that decision.
- Containment gaps. The pre-scan decodes only the basic character references, so a URL
  written with a named one (`&colon;`) still panics Blitz and is caught as `EnginePanic`;
  the stack overflow and `panic = "abort"` cases above have no defence beyond the depth
  limit and the stack size.
- `HtmlDocument` (T11) must expose the load-error list the engine document keeps.
- Parsing once at the adapter boundary into typed values: resource URLs are typed
  (`ResourceUrl`) and limits are typed, but HTML and CSS values are still parsed by
  Blitz and Stylo, not converted to ohmy's domain types until the display-list task.
- Decode failures that Blitz does not report (CSS background images, fonts with a sound
  header and corrupt tables) are not surfaced.

## Supply chain

- `Cargo.lock` is committed and CI builds with `--locked`.
- `cargo deny` checks advisories, licenses, and sources on every change. Advisory
  ignores in `deny.toml` carry a reason and a date.
- Cargo's `registry.global-min-publish-age` holds fresh resolves to releases at
  least seven days old.
- GitHub Actions run with `contents: read` unless a job needs more, third-party
  actions are pinned by commit SHA, and no workflow uses `pull_request_target`
  or `workflow_run` chains.
- Dependabot groups the `gpui-pre` family into one pull request. Nobody
  auto-merges it. See `docs/dependency-pins.md` for the bump policy.
