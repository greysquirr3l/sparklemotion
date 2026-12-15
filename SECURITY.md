# Security policy

## Reporting a vulnerability

Use GitHub private vulnerability reporting on this repository (Security tab,
"Report a vulnerability"). Don't open a public issue for a security problem.
Expect an acknowledgement within a few days.

Only the latest release and `main` get fixes while the crate is pre-1.0.

## Untrusted-content model

Sparklemotion is meant to render HTML and CSS documents that may come from untrusted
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
  requests per document, `data:` URL bytes, CSS nesting and rule count, and an estimate of
  cascade cost (`max_selector_work`: sibling combinators and `:nth-*` selectors over wide
  documents, and the number of selector tokens times the number of elements).
  A crossing returns a typed error naming the limit. Document limits are checked before the parse
  and again on the finished tree. These bound sizes and counts, not CPU time, and image
  formats other than PNG, GIF, JPEG, WebP and BMP are only held to the byte limits. SVG
  is not decoded at all (blitz-dom is built without its `svg` feature): usvg reads any local
  file named by an SVG `<image href>` and blocks on a FIFO, and Blitz has no hook to stop
  it. SVG images and inline `<svg>` draw nothing. See `docs/security.md`.
- Graceful degradation in the engine adapter: a missing or refused resource leaves an
  empty box or a fallback font, a CSS parse error drops the rule, and each failure is
  kept once in a typed, capped error list (`EngineDocument::take_resource_errors`).
  Corrupt images and fonts whose header is broken are reported. URLs Blitz cannot
  resolve and `@import` rules with no target are cut out, and numbers too large for float
  layout (in CSS and in the HTML length attributes Blitz reads) are clamped, each on the span
  of one real token and nothing else (CSS is tokenised with the parser Stylo uses), before
  Blitz sees them. `docs/security.md` lists what each rewrite changes and never touches. A
  geometry query after a change to the tree and before `resolve` returns
  `EngineError::NeedsResolve` instead of reaching Blitz. A panic inside Blitz, Stylo, Taffy or Parley that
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

What T07 did not finish, and the gaps it leaves open. T27 closes this section.

- Two CSS shim limits, `max_css_input_bytes` and `max_css_rewrites`, are defined in
  `Limits` but nothing reads them until the CSS shim (T17) lands.
- CPU-time policy, and a known gap deferred to T27. `max_selector_work` is an estimate that
  covers `~`, `+`, `:nth-*` and `:is` (through the token count). It refuses the shapes that
  were measured to cost minutes (a 25-byte `p:has(~ p ~ p)` over 9 500 siblings cost 47 s; 2 000
  rules of `p.a:not(.zN):nth-child(2n+N) + p` cost 43 s). It does not cover the structural
  pseudo-classes (`:first-child`, `:last-child`, `:only-child`), `:has()` with any relative
  selector, or `:not()` around them. A stylesheet of about 100 KB of those rules can keep the
  calling thread busy for minutes with the default limits: `p.a:last-child:not(.zN)` costs
  about 14 ms per rule over 9 500 siblings, and the 10 930 rules the estimate admits take about
  150 s; `p:has(> p.zN)` with the 14 242 admitted rules takes over 400 s; `p:has(p p.zN)` over
  40 s; `p:not(:has(.zN))` over 40 s. There is no timeout and no work budget, because Blitz's
  cascade cannot be interrupted. Hosts must run untrusted documents on a worker thread with a
  large stack (at least 1 MiB in a release build, 8 MiB in a debug build) and, ideally, in a
  separate process they can kill. T27 decides between default-deny selector charging and
  process isolation. The estimate also does not model custom property chains, `calc()` trees or
  animation counts. `<iframe srcdoc>` sub-documents are never populated in blitz-dom
  0.3.0-beta.4, so their cascade costs nothing; T27 re-checks this on a Blitz upgrade.
- Two scan/parser disagreements found by the property tests are not fixed. A foreign
  element's end tag can close an HTML element opened before the foreign root, which the scan
  does not track; and a `<select><option><!-- <!--><div><?<div><svg><style></div><![CDATA[<textarea>`
  shape followed by a `<link>` confuses it too. Each causes only a contained `EnginePanic`, not
  an abort. The exact inputs are in `docs/security.md`.
- Containment soundness. Panics in Blitz, Stylo, Taffy and Parley are caught with
  `catch_unwind` and reported as `EnginePanic`, and the document is then poisoned. Not
  settled: a stack overflow aborts the process and has no defence beyond the depth limit and
  the stack size, and a panic inside a destructor during unwinding aborts it too; a host built with `panic = "abort"` gets no containment at all (T27 should
  say so in the host guidance and decide on a `panic` policy for hosts); the containment flag
  is thread-local, so a panic on a thread Blitz does not run on (a rayon worker used by Stylo,
  a font-loading thread) is not attributed to the call and could print or abort; and Fontique
  keeps process-global font state that a contained panic may leave half-updated. The pre-scan
  also decodes only some character references, so a URL written with a named one
  (`&colon;`) still panics Blitz and is caught as `EnginePanic`.
- Numbers past float layout are clamped one at a time. A product of bounded numbers (`em`
  times a large `font-size`, `zoom` times a length, a multiplying `calc()`, nested negative
  margins) can still reach Parley's assertion; the result is `EnginePanic`, not a crash.
- Re-run the corpus (the six pattern_lab pages, the matrix and the proptests) against the
  final dependency versions.
- `HtmlDocument` (T11) must expose the load-error list the engine document keeps.
- Parsing once at the adapter boundary into typed values: resource URLs are typed
  (`ResourceUrl`) and limits are typed, but HTML and CSS values are still parsed by
  Blitz and Stylo, not converted to Sparklemotion's domain types until the display-list task.
- Decode failures that Blitz does not report (CSS background images, fonts with a sound
  header and corrupt tables) are not surfaced.

## Supply chain

- `Cargo.lock` is committed and CI builds with `--locked`.
- `cargo deny` checks advisories, licenses, and sources on every change. Advisory
  ignores in `deny.toml` carry a reason and a date.
- Cargo's `registry.global-min-publish-age` holds fresh resolves to releases at
  least seven days old. Two releases were taken early, each recorded with an
  audit in `docs/dependency-pins.md`: `pin-project-lite` 0.2.19 on 2026-12-02,
  because upstream yanked every earlier version in the same hour, and
  `serde_json` 1.0.157 on 2026-12-08, the fix for RUSTSEC-2026-0649.
- GitHub Actions run with `contents: read` unless a job needs more, third-party
  actions are pinned by commit SHA, and no workflow uses `pull_request_target`
  or `workflow_run` chains.
- Dependabot groups the `gpui-pre` family into one pull request. Nobody
  auto-merges it. See `docs/dependency-pins.md` for the bump policy.
