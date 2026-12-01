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

- It looks at the file with `metadata` before opening it, and refuses anything that is not a
  regular file. Opening a FIFO for reading waits for a writer, so a `mkfifo` inside the
  served directory used to hang the load forever. On Unix the open also passes `O_NONBLOCK`
  and `O_NOFOLLOW`, so a file swapped for a FIFO after the look cannot block it either, and
  the opened handle is checked again with `fstat`. Tests: `file_loader_refuses_a_fifo_*` in
  `engine/loader/tests.rs`.
- `OutsideRoot` carries the URL that was requested and nothing about where it resolved to.
  The canonical path of a file outside the root would tell a document, through
  `take_resource_errors`, which files exist elsewhere. For the same reason a path outside the
  root that does not exist is also `OutsideRoot` (decided by resolving `.` and `..` in the
  text), so "outside" and "not found" cannot be told apart from outside the root.
- The read is bounded by `take(max + 1)`, so a file that grows between the size check and the
  read cannot return more than the limit.
- The check and the open are still separate steps: a local process that can swap files or
  directories inside the served directory at the right moment can win that race (`O_NOFOLLOW`
  covers only the last path component). Do not serve a directory an attacker can write to.

`EmbeddedLoader` serves bytes compiled into the program and `ChainLoader` tries loaders in
order. A document with no base URL resolves relative references against
`embedded://document/`, because Blitz panics on a relative `@import` when there is no base
(found by the property tests). A base URL that cannot be a base (`data:`, `javascript:`,
`about:`, `mailto:`) is `InvalidBaseUrl`: Blitz panics on every relative reference against it.

### Values Blitz cannot resolve

Blitz resolves some URLs with an `expect` (`<link href>` and `<img src>` while the tree is
built, a form `action` on submit) and unwraps the target of an `@import`. An unresolvable
value panics the whole call. Reproduced with the default limits and no loader:
`<img src="http://[">`, `href="http://a:99999/x"`, `href="https://exa mple.com/x"`,
`<style>@import '';</style>`, `@import url( );`.

The pre-scan (`html_scan.rs`, `css_scan.rs`) resolves every `href`, `src`, `action`,
`formaction`, `poster`, `data` and `background` value against the base URL with the same
`Url::join` Blitz uses, and every `@import` target (after CSS escapes) the same way. A value
that fails is cut out before Blitz sees the text: the attribute is renamed to
`data-ohmy-refused`, the `@import` becomes an unknown at-rule, and one
`LoadError::Unresolvable` is recorded. The rest of the document renders. The mutation API
refuses such a value with `EngineError::UnresolvableUrl` instead. `srcset` is not read by
Blitz and is not checked.

The scan is a tokenizer, not the HTML parser, and a disagreement with the parser is how a
value gets past it. Two were found by the property tests and closed: inside `svg` and `math`
a `<style>` is not raw text (its tags are tags), and `</` followed by anything but a letter is
a bogus comment, so a tag written inside it is not a tag. Others may exist; containment is
what catches them.

The scan decodes the character references `&lt; &gt; &amp; &quot; &apos;` and numeric ones,
not the named references (`&colon;`). A URL written with one of those looks relative to the
scan and absolute to Blitz, so it gets through and the panic still happens; panic containment
(below) turns it into `EngineError::EnginePanic`. Tested with `<img src='http&colon;//['>`.

Tests: `hardening_traversal_*` (encodings of `..`, absolute paths, hosts, NUL, directories,
symlinks to files and directories, dangling and looping links, a base reached through a link,
a whole document pulling `../evil.css`, and a generated-path property test), provider tests
in `engine/provider/tests.rs`.

### SVG: unsupported

blitz-dom parses SVG (an `<img>` of SVG bytes, a CSS `url()` to one, an inline `<svg>`) with
`usvg::Options::default()`. That options value resolves an `<image href>` by calling
`Path::exists` and `std::fs::read` on the path, with no allowlist. Reproduced: a `data:` SVG
holding `<image href="/some/file">` decoded any readable image file into the rendering, and
pointing the href at a FIFO hung `from_html` for good. The same happens through an inline
`<svg><image href=...>`, a CSS `background:url(data:image/svg+xml,...)`, and any SVG a loader
returns. Blitz has no hook to replace the resolver and the crate cannot be patched here.

Two options were weighed. Sanitising every SVG byte stream and inline `<svg>` subtree would
have to cover `<image href>` and `xlink:href`, `<use>` to external files, `<feImage>`,
`<pattern>`, `<mask>`, `<filter>` and CSS `url()` inside SVG `style`, and an inline subtree is
serialised and re-parsed by Blitz after the HTML scan, so the proof would rest on a second
tokenizer that must agree with usvg's XML parser. That cannot be shown safe. The option taken
is to build blitz-dom without its `svg` feature (`crates/ohmy/Cargo.toml` lists the other
default features by hand; re-check the list when Blitz is bumped).

What this costs: no SVG anywhere in a document. An SVG image keeps an empty box of the size
given by `width` and `height` and is reported once as `Undecodable { what: "image" }`; an
inline `<svg>` is an unknown element. The pattern_lab pages hold no `<svg` and no `.svg`
reference. To turn SVG back on, Blitz would need to accept an `ImageHrefResolver` (a `usvg`
`Options` field) that serves `data:` hrefs and refuses the rest. `docs/css-support-matrix.md`
records SVG as unsupported.

Tests: `hardening_svg_*` in `engine/tests/hardening/svg.rs`. Each case puts a FIFO at the
path and runs the load on a thread with a 20 s deadline; the FIFO is the detector, because an
SVG that reads the path opens it and blocks. With the `svg` feature turned on, four of the
five cases time out (checked by turning it on once). The tests do not read a marker file's
access time, which is unreliable on filesystems mounted `noatime`.

### Panic containment

Hostile input has found panics in Blitz, Stylo and Parley (an unresolvable URL, an empty
`@import`, `padding:1e38px`, a `rowspan` that overflows the table's `u16` counters). The
pre-scan removes the inputs found so far. Everything else is caught: every call into Blitz
(`from_html`, `add_stylesheet`, `resolve`, `flush_styles`, `set_media`, every mutation,
selector and layout query, hit test, `rect_of`, `layout_snapshot`) runs inside
`std::panic::catch_unwind` (`engine/guard.rs`) and returns `EngineError::EnginePanic { stage,
message }`. After a panic in a call on an existing document the document is poisoned: later
calls return `EngineError::Poisoned { stage }` and never touch the Blitz document, and the
lookups that cannot fail (`element_by_id`, `root`, `supports`) answer as if it were empty.
`from_html` keeps no state after a panic. `is_poisoned()` reports it.

What this does not do:

- **Stack overflows are not panics.** They abort the process and nothing here catches them.
  See the depth limit below.
- **`panic = "abort"` hosts get nothing.** With that profile setting a panic ends the process
  before `catch_unwind` can run.
- **The default panic hook still prints to stderr.** `catch_unwind` runs after the hook. The
  opt-in `silence_contained_panics()` installs a process-wide hook that skips the message for
  panics raised inside an engine call and forwards the rest to the previous hook. It is not
  installed for you.
- Lookups that read a node's stored data (`attribute`, `classes`, `text_content`, ...) do not
  run inside `catch_unwind`; they never call into Blitz's computation, and they refuse a
  poisoned document.

Tests: `hardening_contain_*` in `engine/tests/hardening/contain.rs`: the reproduced
documents, the `&colon;` document that still panics (`EnginePanic` from `from_html`), a
simulated panic in a stateful call and every call that must then refuse, and the
proptest generators, which emit malformed URLs, empty imports, extreme numbers, huge spans and
long runs.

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
| `max_dom_depth` (`DomDepth`) | 128 | Stylo and Taffy recurse once per level. Measured in release builds on a thread with a 1 MiB stack: 19 nesting shapes (flex, grid, float, table, inline-block, absolute, `ul`/`li`, `fieldset`, `details`, ...) all passed at 160 levels, `display:grid` failed at 200, and on 512 KiB `display:grid` failed at 100. 128 leaves about 20 percent under the worst shape that passed on 1 MiB. **Minimum stack: 1 MiB, release build.** A debug build uses about 16 KiB per level and needs about 8 MiB at 128 (the tests run the deepest page on an 8 MiB thread; a 2 MiB test thread overflowed at about 120 levels). | pre-scan, then exact check on the finished tree | `EngineError::LimitExceeded` |
| `max_node_count` (`NodeCount`) | 20 000 | Bounds tree memory (about 0.55 KiB per node measured) and, more importantly, cascade and layout time, which grow faster than the node count (see "What a hostile document can still cost"). The six pattern_lab pages have 90 to 880 elements. Also enforced on the mutation API. | pre-scan, then exact check; mutation API | `EngineError::LimitExceeded` |
| `max_attributes_per_element` (`AttributeCount`) | 128 | Real elements have a handful; bounds per-element memory. | pre-scan, then exact check | `EngineError::LimitExceeded` |
| `max_stylesheet_bytes` (`StylesheetBytes`) | 1 MiB | One sheet. Bounds Stylo's parse work. | `add_stylesheet`; `<style>` in the pre-scan; linked and imported sheets when loaded | `EngineError::` or `LoadError::LimitExceeded` |
| `max_inline_style_bytes` (`InlineStyleBytes`) | 64 KiB | One `style` attribute, and one value given to `set_style_property`. Real ones are under a few KiB. | pre-scan, exact tree check, `set_attribute`, `set_style_property` | `EngineError::LimitExceeded` |
| `max_table_columns` (`TableColumns`) | 1000 | The most columns of one table row, counting `colspan`, and the `colspan` of every cell with a `rowspan` together (a rowspan cell keeps its columns occupied in later rows). Blitz lays tables out with `u16` counters and panics when they overflow (the HTML spec also caps `colspan` at 1000). | pre-scan | `EngineError::LimitExceeded` |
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
   bomb or a 3.2 MB attribute bomb allocates 20 bytes (the error); a `srcdoc` bomb allocates
   one decoded copy of the value (2.85 MB for a 2.85 MB value). A start tag that ends in `/>`
   closes nothing unless the element is void or inside `svg` or `math`, so `<div/>` counts as
   open: 90 000 of them used to pass the scan and reach Blitz, which built a 90 000-deep tree
   and refused it after 46 s. They are now refused by the scan in milliseconds. The scan also
   finds the values Blitz cannot resolve and the numbers it cannot lay out (see above).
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

### Memory

Measured on the development machine (macOS, aarch64, debug build, `cargo test -p ohmy
--features document --test hardening_memory -- --nocapture`):

| Document | Result | Memory |
|---|---|---|
| 3.5 MiB of `<i></i>` (node bomb) | refused by the pre-scan | +20 bytes |
| 600 000 nested `<div>` | refused by the pre-scan | +20 bytes |
| one `<p>` with 800 000 attributes | refused by the pre-scan | +20 bytes |
| `<iframe srcdoc>` holding 150 000 elements | refused by the pre-scan | +2.85 MB (one decoded copy) |
| 1 MB selector chain, 500 000 nested blocks, 300 000 rules, 3 MiB sheet | `add_stylesheet` refused | +0 bytes |
| image header claiming 100 000 x 100 000 | refused from its 33-byte header | same as a trivial page (about 1.1 MB, Blitz's one-time setup) |
| 19 000 `<span>` (under the node limit) | accepted | +12 MiB to parse |
| 126 nested `<div>` (the deepest allowed) | accepted | under 1 MiB, but needs a stack of about 8 MiB in a debug build |
| 2 000 elements with 127 attributes each | accepted | +15 MiB |

The memory test asserts bounds, not exact numbers, except for the refusals: a refusal before
the parse must allocate under 1 KiB (the 20 bytes is the error value), and the three
node, depth, attribute and stylesheet rows are asserted that way. It is one `#[test]` in its own binary because the
counting allocator is process-wide, so it measures the whole process, and any other thread
allocating during a case would add to the peak. The accepted-document rows are loose upper
bounds (hundreds of MiB), not measurements. It does not measure time.

### Time

Limits bound sizes and counts. They do not bound CPU time, and no code here interrupts a
cascade or a layout: Blitz runs them on the calling thread to the end. A document that is
inside every limit can still cost seconds of CPU on that thread, and for the selector shapes
below, minutes.

Measured in **release** builds (macOS, aarch64, 64 MiB stack, `Limits::unlimited()` so the
shape can exceed the defaults where the table says so). `resolve` is the cascade plus layout;
`snapshot` is `layout_snapshot()`:

| Document | Nodes | resolve | snapshot |
|---|---|---|---|
| `<span>x </span>` x 20 000 | 20 003 elements | 0.09 s | 5 ms (7.0 s before the one-pass fix) |
| `<span>word</span> ` x 10 000 in a 300 px div | 10 004 elements | 0.12 s | 6 ms |
| the same x 30 000 | 30 004 elements (over the default) | 0.70 s | 12 ms (76 s before) |
| `<i style="position:sticky">` x 30 000 | 30 004 elements (over the default) | 0.23 s | 18 ms (12.2 s before) |
| `<div>x</div>` x 20 000 | 20 003 elements | 0.21 s | 2 ms |
| 10 000 table rows of two cells | 30 005 elements (over the default) | 0.16 s | 3 ms |
| flex-wrap container with 20 000 items | 20 004 elements | 0.21 s | 4 ms |
| `div:has(p b i)`, `:has(:has(:has(p)))` over 5 000 `<p><b><i>` groups | 15 005 elements | 0.20 s | 11 ms |
| 50 rules `div p.a:not(.zN):nth-child(2n+N) ~ p` over 20 000 `<p class=a>` | 20 005 elements | 6.2 s | 6 ms |
| 200 of the same rules over 2 000 `<p>` | 2 005 elements | 0.71 s | 0.2 ms |
| 500 of the same rules over 2 000 `<p>` | 2 005 elements | 6.2 s | 0.1 ms |
| 1 000 of the same rules over 5 000 `<p>` | 5 005 elements | **73 s** | 0.6 ms |
| `p ~ p ~ p ~ p:nth-last-child(odd)` (plus two more sibling rules) over 2 000 `<p>` | 2 005 elements | 0.94 s | 1 ms |
| the same over 5 000 `<p>` | 5 005 elements | 13 s | 2 ms |
| the same over 10 000 `<p>` | 10 005 elements | **117 s** | 1 ms |
| the same over 20 000 `<p>` | about 20 000 elements | **over 150 s** (stopped) | - |

What this shows:

- Layout of 20 000 simple nodes is a fraction of a second, and `layout_snapshot` is linear.
  The quadratic cost in `layout_snapshot` was ohmy's own: it asked Blitz for the box of each
  inline element, and Blitz walks the whole paragraph for each answer. `engine/snapshot.rs`
  now reads each paragraph once. `rect_of` on a single inline element is still proportional to
  its paragraph, so calling it in a loop over every span of a large paragraph is quadratic.
- **The cascade is not bounded by the node limit.** Rules with sibling combinators
  (`~`, `+`, `:nth-child`, `:nth-last-child`) cost about the square of the sibling count
  times the number of such rules, so a document with 5 000 siblings and one kilobyte-sized
  sheet takes minutes. Lowering the node default from 100 000 to 20 000 cut the worst case a
  lot, but it did not make the cascade bounded: the 20 000-sibling row was stopped after 150 s.
- Real pages are far from this. The six pattern_lab pages (90 to 880 elements, 13 to 92 KB)
  load, resolve and snapshot in 0.12 to 1.2 s each in release builds under the default limits.

The host must treat a hostile document as able to take minutes of one core, and must not
parse or lay it out on its UI thread. Build the `EngineDocument` on a worker thread (it is
not `Send`, so it cannot move there afterwards) with a large stack (see below), and for fully
hostile input run it in a separate process that the host can kill. **T27 (the security review)
owns the CPU-time decision**: a work budget or a watchdog needs a hook Blitz does not have.

### Stack

The tree is walked recursively by Stylo and Taffy, so nesting depth costs stack, and a stack
overflow aborts the process: `catch_unwind` does not see it.

Measured in release builds, `from_html`, `resolve` and `layout_snapshot` on a thread with the
given stack, 19 nesting shapes at each depth (nested `div`, flex, grid, float, table, fixed
table, inline-block, absolute, `ul`/`li`, `b`/`i`, column flex, `fieldset`, `details`, mixed
flex/grid/float, inline text, multicol, positioned with overflow, transform):

| Stack | Depth that all shapes survived | First failure |
|---|---|---|
| 1 MiB | 160 | `display:grid` at 200 |
| 512 KiB | none (a `display:grid` chain failed at 100) | 15 of 19 shapes failed at 254 |

Hence the default `max_dom_depth` of 128 (the levels counted include `html` and `body`) and
the stated minimum: **1 MiB of stack in a release build**. A debug build uses about 16 KiB
per level and needs about 8 MiB at 128 levels; a 2 MiB test thread overflowed at about 120.
The earlier claim that depth 256 fits "400 levels in 1 MiB" was wrong: it came from nesting
plain `div`s only, which are the cheapest shape. The mutation API enforces the same depth
limit (`append_element` x 5 000 followed by `resolve` used to abort an 8 MiB stack).

### What else this does not stop

- **Images in formats the header check does not read** (ICO, TIFF, and anything else the
  `image` crate may decode): only the byte limits apply to them. Decode failures of CSS
  `background-image` are not reported, only `<img>` ones. SVG is not decoded at all (see
  "SVG: unsupported").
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
- **Numbers past float layout.** A CSS number whose magnitude is over 33 554 428 (about 2^25,
  where Blink and Firefox clamp layout values) is replaced by 33 554 428 in `style`
  attributes, `<style>` text, added and loaded stylesheets, and values set through the
  mutation API (`css_lengths.rs`). Without it `padding:1e38px` makes Parley assert while it
  breaks a line. The pass skips comments, strings and `url(...)`, but it cannot tell a length
  from a `z-index` or an `opacity`, and it does not see a number built by `calc()` from
  smaller ones (`calc(3e7px * 3e7)`), so containment remains the backstop.
- **Loaded stylesheets and pages are rewritten, not only checked.** The bytes a loader returns
  go through the same scans, and what Blitz receives is the cleaned text (`Admitted` in
  `admission.rs`). A stylesheet or page that is not valid UTF-8 is left alone; Blitz drops
  such a stylesheet and decodes such a page with replacement characters.
- **Host mutation.** `append_element`, `append_text`, `set_text` and `remove` keep a node
  count and are held to `max_node_count` and `max_dom_depth`; `set_attribute` holds `style`
  to `max_inline_style_bytes` and rejects a URL attribute that does not resolve (and
  `set_style_property` holds its value to the same size); the text set or appended under a
  `<style>` element is scanned as CSS like `add_stylesheet`, so it cannot get past the
  stylesheet, selector, nesting and rule limits that way. The node count starts from the
  parsed tree and is not recounted: Blitz creating nodes of its own during a mutation is not
  seen.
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
