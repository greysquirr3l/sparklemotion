# Untrusted content: threat model, limits, and what is not covered

ohmy renders HTML and CSS that may come from someone else. This page says what the engine
adapter does about that, which limits exist and what they default to, and what a hostile
document can still cost before a limit stops it. The code is under
`crates/ohmy/src/adapters/secondary/engine/`; the tests are the ones whose names contain
`hardening` (`cargo test -p ohmy --features document hardening`).

Scope: this covers the engine adapter (the `document` feature). The GPUI view, input, and the
`html!` macro do not parse untrusted text and are not covered here. `SECURITY.md` has the
short list and the reporting address.

## Threat model

The attacker controls the bytes of a document: its HTML, its stylesheets, and the URLs it
refers to. The host application is trusted. The attacker wants one of:

- code execution (a script, a handler, a `javascript:` URL);
- reading a local file the host did not mean to expose (path traversal, symlinks, `file:`);
- reaching the network on the user's behalf (a tracking pixel, SSRF);
- exhausting memory, stack or time in the host process (deep nesting, huge counts, selector
  bombs, recursive imports, decompression bombs, giant images);
- crashing the host through an engine panic on malformed input.

Not in scope: attacks on the machine through the font or image decoders themselves (Blitz,
Parley, `image`, `usvg` are third-party parsers; their own bugs are tracked through
`cargo deny` advisories), and a malicious host. The mutation API (`set_attribute`,
`append_element`, ...) is driven by the host, so it is not a way for an attacker to reach the
engine, but it is still counted against the node and depth limits and its style text is
still scanned.

## What the design does

Fail-secure by default: no script engine, no network, no file access unless the host hands
the document a loader, and every limit on.

### No script execution

blitz-dom is built without a script runtime and no crate in the workspace depends on a
JavaScript engine. `<script>` content, `<script src>`, inline handler attributes (`onclick`
and the rest), `javascript:` and `vbscript:` URLs, and `<iframe srcdoc>` scripts are inert
text. A `<script src>` is never requested. A `javascript:` URL stops at the URL check and is
recorded as `LoadError::ScriptUrl`; it never reaches a loader.

Tests: `hardening_script_*` in `engine/tests/hardening/scripts.rs`. One checks that no known
JavaScript engine crate is in `Cargo.lock`. That check is skipped when no lockfile sits above
the crate (a packaged crate), so it is a workspace check, not a published-crate guarantee.

### Resource URLs and loaders

Every resource a document asks for (stylesheet, `@import`, image, font, iframe source) goes
through one provider (`engine/provider.rs`) in this order:

1. request budget and `@import` depth (`admission.rs`);
2. scheme: `http`, `https`, `ftp`, `ws`, `wss` give `LoadError::NetworkDisabled` and there is
   no network loader to fall back to; `javascript:` and `vbscript:` give `ScriptUrl`;
3. `data:` URLs are decoded in place if the URL text is within `max_data_url_bytes`, otherwise
   refused (`LimitExceeded`); a malformed one is `InvalidPath`;
4. everything else goes to the host's `ResourceLoader`, or fails with `NoLoader` if there is
   none;
5. the bytes the loader returned are checked (below).

`ResourceUrl` is the typed value a loader receives. `ResourceUrl::parse` and `from_url` refuse
text that is not an absolute URL and script URLs, so a loader never sees them.

`FileLoader` serves one canonicalised directory. It canonicalises the root once, then
canonicalises every requested path (which resolves `..`, symlinks and percent-encoded
separators) and compares canonical paths with `Path::starts_with`, not strings. A path that
resolves outside is `OutsideRoot`; a dangling link or loop is `NotFound`/`Io`; a directory or
other non-regular file is `InvalidPath`; a file host (`file://evil/share`) is `InvalidPath`.
The read is bounded by `take(max + 1)`, so a file that grows between the size check and the
read cannot return more than the limit. The check and the open are still two steps: a local
process that can swap files inside the served directory at the right moment can win that
race. Do not serve a directory an attacker can write to.

`EmbeddedLoader` serves bytes compiled into the program and `ChainLoader` tries loaders in
order. A document with no base URL resolves relative references against
`embedded://document/`, because Blitz panics on a relative `@import` when there is no base
(found by the property tests).

Tests: `hardening_traversal_*` (encodings of `..`, absolute paths, hosts, NUL, directories,
symlinks to files and directories, dangling and looping links, a base reached through a link,
a whole document pulling `../evil.css`, and a generated-path property test), provider tests
in `engine/provider/tests.rs`.

### Graceful degradation

Blitz holds rendering until every critical resource answers, so a refused or failed load is
answered with empty bytes and a typed `LoadError` is kept. The page then renders without the
resource:

| Failure | What renders | What is reported |
|---|---|---|
| Missing or refused image | an empty box, at the size given by `width`/`height` if any; layout goes on. No `alt` text is painted that the tests could see (Blitz beta.4); T08/T09 decide whether to draw it. | `NotFound`, `LimitExceeded`, ... |
| Image bytes the decoder rejects | an empty box | `Undecodable { what: "image" }`, once, after the first `resolve` |
| Corrupt font | text falls back to the next family in `font-family` | `Undecodable { what: "font" }` if the header is inconsistent; otherwise nothing (see below) |
| Font over `max_font_bytes` | fallback family | `LimitExceeded { FontBytes }` |
| CSS parse error | the rule is dropped, as in a browser; later rules apply | nothing: a parse error is not a load error |
| Stylesheet over a CSS limit | that sheet is empty | `LimitExceeded` (linked) or `Err` (added) |

Each distinct failure is kept once (a repeat of the same error is ignored) and the list holds
`max_recorded_errors` entries, then a trailing `Overflow { dropped }` counts the rest.

The UI layer reads them through `EngineDocument::take_resource_errors`, which drains the
list. T11's `HtmlDocument` wraps `EngineDocument` and must expose the same list.

Tests: `hardening_failure_*`.

## Limits

All limits are fields of `Limits` (`engine/limits.rs`), each named by a `LimitKind` in the
error. `Limits::default()` is meant for untrusted input; `Limits::unlimited()` is for content
you ship yourself. Errors say which limit and the value where the check stopped; counts stop
at the first crossing, so `observed` is `max + 1` for counts, not the real total.

| Field (`LimitKind`) | Default | Why | Enforced | Error |
|---|---|---|---|---|
| `max_text_bytes` (`HtmlBytes`) | 4 MiB | Bounds the work of every later check; real pages are far smaller. | before parse | `EngineError::LimitExceeded` |
| `max_dom_depth` (`DomDepth`) | 256 | Stylo and Taffy recurse once per level. Release builds use about 2 KiB of stack per level and fit 400+ levels in a 1 MiB stack (the Windows main thread). Debug builds use about 16 KiB and need an 8 MiB stack at 256. | pre-scan, then exact check on the finished tree | `EngineError::LimitExceeded` |
| `max_node_count` (`NodeCount`) | 100 000 | Bounds tree memory (about 0.55 KiB per node measured) and layout time. | pre-scan, then exact check | `EngineError::LimitExceeded` |
| `max_attributes_per_element` (`AttributeCount`) | 128 | Real elements have a handful; bounds per-element memory. | pre-scan, then exact check | `EngineError::LimitExceeded` |
| `max_stylesheet_bytes` (`StylesheetBytes`) | 1 MiB | One sheet. Bounds Stylo's parse work. | `add_stylesheet`; `<style>` in the pre-scan; linked and imported sheets when loaded | `EngineError::` or `LoadError::LimitExceeded` |
| `max_selector_complexity` (`SelectorComplexity`) | 512 tokens | Real selectors are under 30; this stops `a b c d ...` and `:is(:is(...))` bombs. | same three places | same |
| `max_import_depth` (`ImportDepth`) | 4 | Blitz stops at 16 on its own. Counted from a linked sheet as depth 0. | when the import is requested | `LoadError::LimitExceeded` |
| `max_image_pixels` (`ImagePixels`) | 16 777 216 (4096 x 4096, 64 MiB decoded) | A decoder allocates width x height x 4. | from the file header, before any decode | `LoadError::LimitExceeded` |
| `max_total_image_pixels` (`TotalImagePixels`) | 67 108 864 (256 MiB decoded) | Many images each under the per-image limit. | header, running total per document | `LoadError::LimitExceeded` |
| `max_font_bytes` (`FontBytes`) | 8 MiB | Fonts are parsed and shaped. Also checked against the uncompressed size a WOFF/WOFF2 header declares. | on load | `LoadError::LimitExceeded` |
| `max_resource_bytes` (`ResourceBytes`) | 8 MiB | One loaded resource. | in the loader (`max_bytes`) and again by the provider | `LoadError::TooLarge` |
| `max_total_resource_bytes` (`TotalResourceBytes`) | 64 MiB | A document with many resources. | running total per document | `LoadError::LimitExceeded` |
| `max_resource_requests` (`ResourceRequests`) | 512 | Stops import and iframe fan-out; requests past it are refused before any loader call. | per document | `LoadError::LimitExceeded` |
| `max_data_url_bytes` (`DataUrlBytes`) | 64 KiB | A `data:` URL is decoded in memory. | on request, before decoding | `LoadError::LimitExceeded` |
| `max_recorded_errors` | 256 | Bounds the error list. | per document | trailing `LoadError::Overflow` |
| `max_css_input_bytes` (`CssInputBytes`) | 4 MiB | All CSS a document carries. | **not enforced yet**: the CSS shim (T17) reads it | - |
| `max_css_nesting_depth` (`CssNestingDepth`) | 32 | Nested `{` blocks. | same three places as selectors; the shim will check its own parse too | same |
| `max_css_rules` (`CssRules`) | 50 000 | Rule blocks per sheet. | same | same |
| `max_css_rewrites` (`CssRewrites`) | 100 000 | Rewrites the shim may apply. | **not enforced yet**: the CSS shim (T17) reads it | - |

A selector token is an identifier run, one of `. # : * [...]`, a combinator (`> + ~ |`), or
whitespace between two operands (the descendant combinator). A comma outside parentheses
starts a new selector. Declarations are never measured.

### Enforced before the parse, after it, or while loading

Blitz builds the tree itself and offers no hook while it does, so the document limits are
checked twice:

1. **Pre-scan (`html_scan.rs`)**: a linear tokenizer pass over the source before Blitz sees it.
   It counts start tags, text runs and comments, tracks nesting, counts attributes, runs the
   CSS scan over `<style>` content, and reads `<iframe srcdoc>` values as nested documents
   (Blitz parses those into sub-documents the tree check does not enter). It stops at the first
   limit crossed and builds nothing. Measured: refusing a 3.5 MiB node bomb, a 3 MB nesting
   bomb or a 3.2 MB attribute bomb allocates 0 bytes; a `srcdoc` bomb allocates one decoded
   copy of the value (2.85 MB for a 2.85 MB value).
2. **Tree check (`dom_check.rs`)**: an exact walk of the finished tree with an explicit stack.
   It exists because the scan under-counts on purpose where the parser repairs markup
   (implied `tbody`, `html`, `body`) and does not deepen for elements the parser closes
   itself (`p`, `li`, `td`, `a`, headings, ...), so it never refuses a document the parser
   would accept within the same limits. A tree the scan let through but the check refuses has
   been built once and is then dropped; its cost is in the table below.
3. **Load time (`admission.rs`)**: image dimensions come from the first bytes of PNG, GIF,
   JPEG, WebP and BMP files; nothing is decoded. Fonts are recognised by magic number and
   sanity-checked (table directory fits, WOFF length matches). HTML returned for an iframe
   source is scanned like the main document. Anything else that is valid UTF-8 is scanned as
   CSS.

The scan has false positives: a document with very many start tags the parser ignores (stray
`<td>` outside a table, a second `<html>`, tags inside `<select>`) is counted as if they
built nodes. That only matters near the limits.

## What a hostile document can still cost

Measured on the development machine (macOS, aarch64, debug build, `cargo test -p ohmy
--features document --test hardening_memory -- --nocapture`; numbers are approximate and
the test asserts only generous bounds):

| Document | Result | Memory |
|---|---|---|
| 3.5 MiB of `<i></i>` (node bomb) | refused by the pre-scan | +0 bytes |
| 600 000 nested `<div>` | refused by the pre-scan | +0 bytes |
| one `<p>` with 800 000 attributes | refused by the pre-scan | +0 bytes |
| `<iframe srcdoc>` holding 150 000 elements | refused by the pre-scan | +2.85 MB (one decoded copy) |
| 1 MB selector chain, 500 000 nested blocks, 300 000 rules, 3 MiB sheet | `add_stylesheet` refused | +0 bytes |
| image header claiming 100 000 x 100 000 | refused from its 33-byte header | same as a trivial page (about 1.1 MB, Blitz's one-time setup) |
| 99 000 `<span>` (under the node limit) | accepted | +55 MiB to parse; cascade and layout took about 14 s in a debug build (10 000 spans: 0.35 s), so layout time grows faster than the node count |
| 254 nested `<div>` (the deepest allowed) | accepted | about 1.1 MiB, but needs a stack of about 4 MiB in a debug build |
| 2 000 elements with 127 attributes each | accepted | +15 MiB |

What this does not stop:

- **CPU time.** Limits bound sizes and counts, not time. A document at the node limit can
  take seconds to lay out (see the 99 000-span row; release builds are several times
  faster). The host should lay out documents it does not trust off the UI thread or under
  a watchdog. `EngineDocument` is not `Send`, so that means building it on the worker thread.
- **Stack.** Depth 256 is safe in release builds on a 1 MiB stack. Debug builds need about
  16 KiB per level; on a 2 MiB thread the deepest safe page is about 120 levels. Lower
  `max_dom_depth` (to about 100) if you run debug builds on small stacks. A stack overflow
  aborts the process.
- **Images in formats the header check does not read** (ICO, TIFF, and anything else the
  `image` crate may decode): only the byte limits apply to them. Decode failures of CSS
  `background-image` are not reported, only `<img>` ones. **SVG is not decoded at all**: the
  engine builds blitz-dom without its `svg` feature, so an SVG resource is refused with a
  decode error instead of being rendered. That is deliberate: `usvg` resolves an `<image>`
  `href` against the filesystem, which would let a document read a local file.
- **WOFF/WOFF2 decompression** is bounded by the size the header declares, not by what the
  decoder produces. A header that lies is the decoder's to catch.
- **Font internals.** The header check catches truncated and garbage files. A file with a
  sound header and corrupt tables reaches the font parser, which rejects it without a report
  from us.
- **`@import` depth counted from a `<style>` element.** Imports from inline `<style>` are
  requested with no known parent, so they count as depth 0 and the chain can be one deeper than
  the limit. Blitz's own limit of 16 still applies. Past 4096 tracked import targets the depth
  tracking stops and only Blitz's limit applies.
- **Fan-out cost.** The request budget stops loader calls at 512, but Blitz still calls the
  provider once per `@import` rule it parses (one 1 MiB sheet can hold about 100 000), and each
  call is cheap but not free.
- **Blitz panics.** The engine contains panics: every call into Blitz, Stylo, Taffy and Parley
  runs inside `guard::contain`, which catches an unwind and reports it as
  `EngineError::EnginePanic` instead of letting it reach the host. The document is marked
  poisoned after one, so later calls fail fast rather than panicking again. This does not
  cover a stack overflow, which aborts without unwinding, nor a build with `panic = "abort"`.
  The inputs found so far are also removed before they reach Blitz: a URL Blitz cannot
  resolve is renamed, an `@import` with no usable target is cut out, a table row wider than
  `max_table_columns` is refused, and a CSS length too large for float layout is clamped.
- **Host mutation.** `set_text`, `append_element` and friends are counted against
  `max_node_count` and `max_dom_depth`, and the text set under a `<style>` element is scanned
  as CSS.
- **The `cargo test` filter.** The tests are selected by name (`hardening`). The memory test is
  its own test binary because it swaps the global allocator.

## For the CSS shim (T17) and the final review (T27)

- T17 reads `max_css_input_bytes`, `max_css_nesting_depth`, `max_css_rules` and
  `max_css_rewrites` from the same `Limits` and reports a crossing as
  `EngineError::LimitExceeded` with the matching `LimitKind`. The engine already enforces
  nesting and rule count on the CSS it passes to Blitz; input bytes and rewrite count are the
  shim's to enforce. Anything the shim rewrites must be re-measured: a rewrite can multiply
  the text.
- T17 must not introduce a network or file path: rewritten `url()` values go back through the
  provider like any other.
- T27 should re-run the corpus, check this page against the code (the defaults are asserted in
  `hardening_limits_defaults_are_the_documented_values`), decide on a CPU-time answer for
  layout, and close the `Planned` section of `SECURITY.md`.
