# Untrusted content: threat model, limits, and what is not covered

Sparklemotion renders HTML and CSS that may come from someone else. This page says what the engine
adapter does about that, which limits exist and what they default to, and what a hostile
document can still cost before a limit stops it. The code is under
`crates/sparklemotion/src/adapters/secondary/engine/`; the tests are the ones whose names contain
`hardening` (`cargo test -p sparklemotion --features document hardening`).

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
`data-sparklemotion-refused`, the `@import` becomes an unknown at-rule, and one
`LoadError::Unresolvable` is recorded. The rest of the document renders. The mutation API
refuses such a value with `EngineError::UnresolvableUrl` instead. `srcset` is not read by
Blitz and is not checked.

The scan is a tokenizer, not the HTML parser, and a disagreement with the parser is how a
value gets past it. Several were found by the property tests and closed (most of them by 50 000-case release runs of the HTML test, which the extended generators made productive): inside `svg` and `math`
a `<style>` is not raw text (its tags are tags), `</` followed by anything but a letter is
a bogus comment, so a tag written inside it is not a tag, and a comment does not always end at
`-->`. The HTML5 tokenizer also ends one at `<!-->` and `<!--->` (abrupt close), at `--!>`, and
at the `>` of a `<!--` that sits inside the comment; a comment with no end runs to the end of
the input. The scan used to look only for `-->`, so `<!--><img src='http://['>` hid the image
from the cut, the parser built it, and Blitz panicked (contained as `EnginePanic`; in one of
150 debug runs the panic happened again while the first unwound, which `catch_unwind` cannot
stop, and the process aborted). `comment_end` in `html_scan.rs` now follows the tokenizer's
comment states. Each input above is a fixed regression test (`hardening_contain_an_abrupt_*`,
`hardening_contain_a_comment_*`, `hardening_scan_comments_end_where_*`), and the property
tests keep a failing case under `proptest-regressions/` so it is replayed first next time
(commit that directory). Their generators cover `<!-->`, `<!--->`, `<!---->`, `--!>`,
`<![CDATA[`, doctype, `<?php ?>`, bogus comments, and the raw-text and RCDATA contexts
(`script`, `style`, `textarea`, `title`, `xmp`, `noscript`, `iframe`, `svg`, `math`).

Found by those runs: an end tag that matches no open `svg` or `math` element
(`<svg></math><title>...`) does not leave foreign content, so the `title` is still an svg element
holding markup; a `<script>` that contains `<!--` is escaped, a `<script` inside it opens a second
level where `</script>` closes only that level, and `-->` leaves both (`script_end`), so the scan
no longer ends the script at the first `</script`; and `<![CDATA[` is a section ending at `]]>`
when the current node is foreign (an integration point with no HTML child open counts) and a bogus
comment ending at the first `>` everywhere else; a `<style>` in foreign content takes the text of all its children as its stylesheet, so one that holds markup is renamed to `sparklemotion-x` and stops being CSS; an `=` where an attribute name should start is part of the name (`<a="<img src=x>`); an element in foreign content has the namespace of the current node (`<math><svg>` holds a MathML element), and an end tag inside an integration point closes only the HTML elements open there. The scan tracks the open foreign elements
(`foreignObject`, `desc` and `title` in `svg`, `mi`, `mo`, `mn`, `ms`, `mtext` in `math` are
integration points whose children are HTML, so `style` there is raw text) to decide these. Others
may exist; containment is what catches them.

The scan decodes the character references `&lt; &gt; &amp; &quot; &apos; &Tab; &NewLine;` and
every numeric one, with or without the closing `;` (`engine/attr_text.rs`), not the other named
references (`&colon;`). A URL written with one of those looks relative to the scan and absolute
to Blitz, so it gets through and the panic still happens; panic containment (below) turns it
into `EngineError::EnginePanic`. Tested with `<img src='http&colon;//['>`.

Tests: `hardening_traversal_*` (encodings of `..`, absolute paths, hosts, NUL, directories,
symlinks to files and directories, dangling and looping links, a base reached through a link,
a whole document pulling `../evil.css`, and a generated-path property test), provider tests
in `engine/provider/tests.rs`.

### What the rewriters change, and what they never touch

Five passes edit the text Blitz is given. Each one is a list of byte ranges in the original
text and what replaces them (`engine/edit.rs`); nothing is re-serialised, so every byte outside
a range comes through as written. A valid document that holds nothing a pass looks for is
passed through byte for byte, and that is tested on generated CSS, on the corruption cases the
second evaluation found, and on real pages (below).

CSS is read with the `cssparser` tokenizer that Stylo uses (`engine/css_tokens.rs`; the crate
is a direct dependency of the `document` feature, pinned to the version already in
`Cargo.lock`). Sparklemotion and Stylo therefore agree on where a token starts and ends. The first
version of the number clamp scanned bytes, took the digits of `#e2e8f0` for the number
`2e8`, and rewrote it to `#e33554428f0`; `#3e2723`, `U+1E9E`, `.col-99999999` and a negative
length (its sign was part of the edit and flipped) were damaged the same way. That bug is the
reason these passes are token-aware.

| Pass | Changes | Never touches |
| --- | --- | --- |
| CSS number clamp (`css_lengths.rs`, `css_tokens.rs`): `style` attributes, `<style>` text, `add_stylesheet`, loaded sheets, `set_style_property`, `set_attribute("style")`, `set_text` under `<style>` | the digits of a `Number`, `Percentage` or `Dimension` token whose magnitude is over the bound for its unit: pixels and unitless numbers 2 097 152, `pt` and `mm` 524 288, `in` 21 845, and `%`, `cm`, `pc`, the font-relative, viewport and container units 52 428. The sign and the unit stay (`-99999999px` becomes `-2097152px`, `1e30EM` becomes `52428EM`) | hex colours (`#9e9e9e`, `#99999999`), identifiers (`.col-99999999`, `k1e99`, `Foo99999999999`), `unicode-range` (`U+1E9E`), strings, comments, `url()`, at-rule names, integers on `z-index` and `order` (Stylo reads them as an `i32` and saturates; tested), anything under the bound |
| `@import` cut (`css_scan.rs`) | the `@import` keyword of a rule whose target is empty or does not resolve against the base URL, which becomes the unknown at-rule `@sparklemotion-x`. The target is read from the string or `url()` token, so escapes (`@\69mport`, `\2f`) are decoded as Stylo decodes them | `@import` in a comment, string, `url()` or custom property; an `@import` that resolves |
| URL cut (`html_scan.rs`) | the attribute name of a `href`, `src`, `action`, `formaction`, `poster`, `data` or `background` whose value does not resolve, renamed to `data-sparklemotion-refused`. The value stays | the same attribute names inside comments, raw-text elements (`script`, `style`, `textarea`, `title`, `xmp`, `noembed`, ...) and other attribute values; `data-href` and similar names; a value that resolves |
| Table span limit (`html_scan.rs`) | nothing: a row wider than `max_table_columns` is refused as a whole | `colspan` and `rowspan` text in comments, scripts, attribute values or other attributes (`data-colspan`) |
| HTML length attributes (`html_lengths.rs`): in the source and through `set_attribute` | the digits of `width` and `height` on table parts, `hr`, `img`, `object`, `embed`, `iframe`, `video`, `marquee`, `input` (`%` allowed); `hspace` and `vspace` on `img`, `object`, `embed`, `marquee`, `input`; `border` on `img`, `object`, `input`; `marginwidth`, `marginheight`, `leftmargin` and `topmargin` on `body`; `width` and `height` on `svg`; and, as a whole value, `rows` and `cols` on `textarea` and `width` and `height` on `img`, `canvas`, `video`, `embed`, `iframe` and `svg` when Rust reads them as an `f32` that is not finite or is over the bound. Same bounds as the CSS clamp, sign and unit kept | attributes Blitz does not read (`cellpadding`, `cellspacing`, `<font size>`, `<input size>`, `<table border>`), `colspan` and `rowspan`, anything in range, `1e30` on an attribute that Blitz reads as `1px` |

An attribute value with character references is decoded first (`width="&#52;0000000"` is a
width of 40 000 000) and, only when a number in it is over the bound, put back whole and
encoded. The same goes for a `style` attribute. A `<table width=40000000>` is the document that
made Parley assert in `layout_max_advance` when the first version only clamped CSS.

The bound is not the 2^25 that Blink and Firefox use for layout. Measured here, a table or a
cell with `width:33554428px` and any text panics Parley (16 000 000 px passes), and a
relative unit multiplies: `33554428em` is 5e8 px at the default font and panics in every
property tried, while `4000000em` does not. So the bounds above are 2^21 px, with the other
units scaled to the pixel size they have at a 16 px font and a 4 000 px viewport. A real
stylesheet does not come near them (the six pattern_lab pages hold no number of six digits or more).

**The clamp does not make layout safe.** It bounds one number at a time. A length built from
two numbers can still overflow, and Parley then asserts, which `guard::contain` turns into
`EnginePanic`: `font-size` times an `em` length, `zoom` times a length (`zoom:2097152` with
`margin:-2097152px` panics), a `calc()` that multiplies, and a chain of nested auto-width boxes
each with a negative margin. A hostile document can still reach the assertion; it cannot do
more than lose its own document.

Tests: `css_tokens/tests.rs` (the corruption table, the signs, the units, strings, comments and
`url()`, imports through escapes, and two generated-CSS tests: safe tokens come back byte for
byte, and a big number among safe tokens is the only thing that changes),
`html_lengths::tests`, `attr_text::tests`, and `hardening_rewrite_*` and `hardening_length_*`
in `engine/tests/hardening/`.

**Real pages.** `hardening_rewrite_real_pages_come_through_byte_for_byte` reads every `.html`
and `.css` under the directory named by `SPARKLEMOTION_FIXTURE_DIR` and checks that each `<style>` text,
`style` attribute and stylesheet is byte for byte what the file holds after the load. It prints
a skip message when the variable is not set (the pattern_lab pages are in a private
repository). Run against the six pattern_lab pages: all six pass, with the widest sibling run
and selector weight printed for each (`SPARKLEMOTION_FIXTURE_DIR=... cargo test -p sparklemotion --features
document --lib -- hardening_rewrite_real_pages --nocapture`).

### SVG: drawn by Sparklemotion, never by Blitz

blitz-dom parses SVG (an `<img>` of SVG bytes, a CSS `url()` to one, an inline `<svg>`) with
`usvg::Options::default()`. That options value resolves an `<image href>` by calling
`Path::exists` and `std::fs::read` on the path, with no allowlist. Reproduced: a `data:` SVG
holding `<image href="/some/file">` decoded any readable image file into the rendering, and
pointing the href at a FIFO hung `from_html` for good. The same happens through an inline
`<svg><image href=...>`, a CSS `background:url(data:image/svg+xml,...)`, and any SVG a loader
returns. Blitz has no hook to replace the resolver and the crate cannot be patched here, so
blitz-dom is still built without its `svg` feature (`crates/sparklemotion/Cargo.toml` lists the other
default features by hand; re-check the list when Blitz is bumped).

Sanitising SVG before Blitz parses it was rejected: it would have to agree with usvg's XML
parser on every form of `href`, which cannot be shown safe. Instead Sparklemotion parses and draws SVG
itself (`engine/svg.rs`) with the usvg and resvg that gpui-pre already links, and builds the
`usvg::Options` it parses with:

- the string resolver refuses every `href` that is not a `data:` URL, so no path, `file:` URL
  or other URL reaches the file system: safe by construction, not by filtering;
- the data resolver takes only `image/png`, `image/jpeg`, `image/gif` and `image/webp`, and
  refuses `image/svg+xml` and `text/plain`, which usvg would parse as nested SVG; each image is
  held to 16 Mpx read from its header, before decoding;
- a fetched SVG is parsed with DTDs refused and at most 100 000 XML nodes; an inline `<svg>` is
  written out by Sparklemotion from the DOM, which bounds it already;
- a drawing is at most 4096 px a side and 16 Mpx; text uses the system fonts.

The usvg library touches the file system in exactly one place, that default string resolver
(audited in usvg 0.48.1 and 0.49.0; `main.rs` is the command-line tool). Re-check on a usvg
bump.

An inline `<svg>` is written out after the cascade (with `currentColor` resolved per element),
parsed, given an image of its intrinsic size so Blitz lays it out like an `<img>`, and drawn by
the display list at its laid-out size and device scale. A fetched SVG is drawn once at its
intrinsic size and handed to Blitz as a PNG. What is not supported: document CSS does not
style the inside of an inline `<svg>` (Stylo's servo build has no `fill`/`stroke`), though
`<style>` inside the SVG does; a fetched SVG is not redrawn at the device scale.

Tests: `hardening_svg_*` in `engine/tests/hardening/svg.rs`. Each case puts a FIFO at the
path and runs the load on a thread with a 60 s deadline; the FIFO is the detector, because an
SVG that reads the path opens it and blocks. With Blitz's `svg` feature turned on, four of the
five cases time out (checked by turning it on once); with Sparklemotion drawing SVG, all finish. The
tests do not read a marker file's access time, which is unreliable on filesystems mounted
`noatime`. `engine/tests/svg.rs` checks that a PNG file named by `href`, `xlink:href` or a
`file:` URL draws nothing while the same PNG as a `data:` URL draws, that nested SVG and
unlisted types are refused, and that a DTD is refused.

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

### Display list builder

`EngineDocument::build_display_list` reads the resolved tree and nothing else: no I/O, no
script, no clock. It refuses a document that was never resolved or whose tree changed since the
last resolve (`NeedsResolve`) and a poisoned one (`Poisoned`) before it touches Blitz, and runs every read
under `catch_unwind` (`EnginePanic`, which poisons the document like any other engine call).

- **Stack.** The walk uses an explicit task stack on the heap, so document depth never costs
  thread stack. Blitz's own recursive passes (cascade, layout) are what `max_dom_depth` bounds.
- **Output size.** `max_display_items` caps the item count and the visit count is held to the same
  number. That is not enough alone: one item can carry a long list, and a 720 KB stylesheet with
  `text-shadow` or `box-shadow` of 60 000 layers on a few thousand elements used to cost 2.5 to
  5.7 GB of resident memory in under 6 s (release build, measured with `/usr/bin/time -l`; macOS
  compresses pages, so the real footprint was larger, 3.9 to 17.5 GB). `max_display_payload`
  now counts payload units (items, glyphs, shadow layers, gradient stops) and the build stops at
  the first crossing, before the memory is allocated. Every list is also capped per element: 64
  shadow layers, 64 background layers (the lowest are dropped), 256 gradient stops (a longer
  gradient is not painted), reported as `ListTruncated`. Shadow and stop lists are shared with
  `Arc`, not copied per glyph run or per tile. The same document builds in about 10 ms and
  111 MB peak. A background layer emits at most 256 tiles (a finer pattern is dropped and
  reported as `TileLimit`). The counting test is
  `display_list::tests::payload`; the manual probes `payload_probe_*` in the same file are
  ignored by default.
- **Memory.** Images are copied out of Blitz into a per-document cache and the table shares the
  copy; the table's image bytes are held to `max_total_image_pixels` times four, and a blob the
  budget cannot hold is refused before it is copied. After each build the cache drops the copies
  that build did not use, so it holds at most one copy of what the last build referenced; a
  replaced image or an unused font is freed by the next build.
  Fonts are not counted against that budget: they are the host's system fonts or web fonts the
  engine already checked against `max_font_bytes`, and a system emoji font is over 100 MB.
- **No new fetches.** The builder never asks a loader for anything. An image that is not in the
  document by then is left out and reported as `UndecodableImage`.
- **Non-finite numbers.** Every length read from layout or style goes through a finiteness
  check before it enters a domain value; a hostile `calc()` that survives to a NaN or an
  infinity becomes zero.

Tests: `display_list_prop_*` (random documents, tight limits), `display_list_a_zero_item_limit_*`.

### Graceful degradation

Blitz holds rendering until every critical resource answers, so a refused or failed load is
answered with empty bytes and a typed `LoadError` is kept. The page then renders without the
resource:

| Failure | What renders | What is reported |
| --- | --- | --- |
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
| --- | --- | --- | --- | --- |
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
| `max_css_input_bytes` (`CssInputBytes`) | 4 MiB | All CSS a document's `<style>` nodes hold together. A removed or replaced sheet frees its share. | by the CSS shim, on every `<style>` text it reads: the parse, `add_stylesheet`, `set_text` and `append_text` under `<style>` | `EngineError::LimitExceeded` |
| `max_css_nesting_depth` (`CssNestingDepth`) | 32 | Nested `{` blocks. | same three places as selectors; the shim walks no deeper and passes deeper blocks through | same |
| `max_css_rules` (`CssRules`) | 50 000 | Rule blocks per sheet. | same; the shim stops rewriting past it | same |
| `max_css_rewrites` (`CssRewrites`) | 100 000 | Rewrites the shim may apply, over all of a document's stylesheets. | by the CSS shim; past it the rest of the CSS passes through as written | a `RewriteLimit` warning from `take_css_diagnostics`, not an error |
| `max_selector_work` (`SelectorWork`) | 2 400 000 000 | An estimate of cascade cost in nanoseconds on the development machine, not a count (see "Time"): sibling-combinator weight times the square of the widest sibling run, plus per-element charges for `+`/`~` selectors, for `:nth-*` selectors, and for every selector token. About 2.4 s. It admits 63 rules of `p.a:not(.zN) + p` over 9 500 siblings, 1 402 of `p.a:not(.zN):nth-child(2n+N)`, 504 rules holding a 100-item `:is(...)`, a single `.x ~ p` up to 3 162 siblings, and a 6 000-rule framework sheet over 2 000 elements. A second estimate, held to the same limit, charges each rule for the elements that carry its name, and covers `:first-child`, `:last-child`, `:only-child`, `:has()` and deep trees (see "The estimate by name"). | on parse (source, linked and imported sheets), `add_stylesheet`, `set_text` and `append_text` under `<style>`, `append_element`, a loaded sheet, and at every `resolve` | `EngineError::LimitExceeded` (or `LoadError::LimitExceeded` for a sheet a loader returns after the parse) |
| `max_display_items` (`DisplayItems`) | 1 000 000 | Items one `build_display_list` call may emit (50 per node at the default node limit). A box emits a bounded number of items, but a style attribute can list thousands of background layers, so the cap stops them. | during the build; the build stops at the first item over the cap | `EngineError::LimitExceeded` |
| `max_display_payload` (`DisplayPayload`) | 4 000 000 | Payload units one `build_display_list` call may allocate: one per item, glyph, shadow layer and gradient stop, each a few dozen bytes, so about 200 MB at the cap. Counted before the memory is allocated. | during the build; the build stops at the first unit over the cap | `EngineError::LimitExceeded` |

A selector token is an identifier run, one of `. # : * [...]`, a combinator (`> + ~ |`), or
whitespace between two operands (the descendant combinator). A comma outside parentheses
starts a new selector. Declarations are never measured.

### Enforced before the parse, after it, or while loading

Blitz builds the tree itself and offers no hook while it does, so the document limits are
checked twice:

1. **Pre-scan (`html_scan.rs`)**: a linear tokenizer pass over the source before Blitz sees it.
   It counts start tags, text runs and comments, tracks nesting, counts attributes, runs the
   CSS scan over `<style>` content, and reads `<iframe srcdoc>` values as nested documents
   (Blitz parses those into sub-documents the tree check does not enter). It keeps the stack
   of open elements the parser keeps, with the namespace each element is in, because that is
   what decides where a tag is read: a tag inside `svg` or `math` holds markup and not
   text, so a URL written in what looks like a raw-text element there is a URL the parser
   builds. It stops at the first limit crossed and builds nothing. Measured: refusing a
   3.5 MiB node bomb or a 3.2 MB attribute bomb allocates 20 bytes (the error), a 3 MB
   nesting bomb allocates the stack of open elements (a few kilobytes, which the depth
   limit bounds and not the document); a `srcdoc` bomb allocates one decoded copy of the
   value (2.85 MB for a 2.85 MB value). A start tag that ends in `/>`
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
`<td>` outside a table, a second `<html>`) is counted as if they built nodes. That only
matters near the limits.

## What a hostile document can still cost

### Memory

Measured on the development machine (macOS, aarch64, debug build, `cargo test -p sparklemotion
--features document --test hardening_memory -- --nocapture`):

| Document | Result | Memory |
| --- | --- | --- |
| 3.5 MiB of `<i></i>` (node bomb) | refused by the pre-scan | +20 bytes |
| 600 000 nested `<div>` | refused by the pre-scan | +20 bytes |
| one `<p>` with 800 000 attributes | refused by the pre-scan | +20 bytes |
| `<iframe srcdoc>` holding 150 000 elements | refused by the pre-scan | +2.85 MB (one decoded copy of the value) |
| 1 MB selector chain, 500 000 nested blocks, 300 000 rules, 3 MiB sheet | `add_stylesheet` refused | +0 bytes |
| image header claiming 100 000 x 100 000 | refused from its 33-byte header | same as a trivial page (about 1.1 MB, Blitz's one-time setup) |
| 19 000 `<span>` (under the node limit) | accepted | +12 MiB to parse |
| 126 nested `<div>` (the deepest allowed) | accepted | under 1 MiB, but needs a stack of about 8 MiB in a debug build |
| 2 000 elements with 127 attributes each | accepted | +15 MiB |

The memory test asserts bounds, not exact numbers. A refusal before the parse must allocate
under 1 KiB (the 20 bytes is the error value), and the node, depth, attribute and stylesheet
rows are asserted that way. The `srcdoc` row is allowed the decoded copy of its own value plus
16 KiB, because the claim is that nothing grows beyond that copy in proportion to the document,
not that the copy is exact (the first version allowed the value's length with 7 bytes of slack
and failed by 96 bytes when the scan gained a field). It is one `#[test]` in its own binary because the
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
| --- | --- | --- | --- |
| `<span>x </span>` x 20 000 | 20 003 elements | 0.09 s | 5 ms (7.0 s before the one-pass fix) |
| `<span>word</span>` x 10 000 in a 300 px div | 10 004 elements | 0.12 s | 6 ms |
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
  The quadratic cost in `layout_snapshot` was Sparklemotion's own: it asked Blitz for the box of each
  inline element, and Blitz walks the whole paragraph for each answer. `engine/snapshot.rs`
  now reads each paragraph once. `rect_of` on a single inline element is still proportional to
  its paragraph, so calling it in a loop over every span of a large paragraph is quadratic.
- **The cascade is not bounded by the node limit.** Some rules cost about the square of the
  sibling count (next section), so a document with 9 500 siblings and a 25-byte sheet takes
  most of a minute. Lowering the node default from 100 000 to 20 000 cut the worst case a lot,
  but it did not make the cascade bounded: the 20 000-sibling row was stopped after 150 s.
- Real pages are far from this. The six pattern_lab pages (90 to 880 elements, 13 to 92 KB)
  load, resolve and snapshot in 0.12 to 1.2 s each in release builds under the default limits.

#### The selector-work estimate

Two evaluations found documents that cost the cascade minutes with default limits. The second:
`<div>` followed by 9 500 `<p>x</p>` (19 000 nodes, inside the node limit) with the one rule
`p:has(~ p ~ p){color:blue}` took 47 s of `resolve` in a release build. The third: the same
siblings as `<p class=a>` with N rules of `p.a:not(.zN):nth-child(2n+N) + p` took 10.2 s for 500
rules (25 KB), 20.3 s for 1 000, 43.4 s for 2 000 (100 KB) and over 120 s for 5 000, with no `~`
in them and an estimate of 0. The first model charged only `~`, and this page said `:nth-*` and
`+` "measured cheap". That was wrong: it had measured one rule at a time, and the cost is per
rule. The scans now keep these numbers, and the estimate is their sum
(`engine/selector_work.rs`, `Limits::max_selector_work`, in nanoseconds):

| Term | Charged for | Constant |
| --- | --- | --- |
| quadratic | each `~` outside `:has(` 240, each `~` inside it 640 | times the square of the widest sibling run |
| sibling position | each `+` or `~` combinator in a selector (anywhere, `:has(+ p)` and `:not(p + p)` included), `:nth-*` or not | per element: 150 + 0.4 x siblings |
| nth | each selector with an `:nth-child`, `:nth-last-child`, `:nth-of-type` or `:nth-last-of-type` and no sibling combinator | 150 per element |
| tokens | every token of every selector (a `:is(...)` list of 100 items is 200 tokens) | 2.5 per element |

The widest sibling run and the element count are the document's own (`dom_check`, kept up to
date by `append_element` and `add_stylesheet`; they never go down). The estimate is refused as
`EngineError::LimitExceeded { limit: SelectorWork, .. }` when it is over
`max_selector_work` (2 400 000 000). It is summed over `<style>` text, `srcdoc`,
`add_stylesheet`, text set or appended under `<style>`, and every sheet the loader returns; the
check runs after the parse, when a stylesheet, a sibling or an element is added, and at every
`resolve`. The check runs after Blitz has parsed the document, and `check_tree` counts the
siblings, but it runs before the cascade. Refusing is the scan's cost, not the cascade's: the
cascade is never reached and the 100 KB attack is refused in about 0.06 s. A loader sheet that arrives after the parse and would
cross the limit is turned away alone (`LoadError::LimitExceeded`).

Measured cost per shape, release build, macOS aarch64, S `<p class=a>x</p>` siblings under one
`<div>`, `Limits::unlimited()`, `resolve` only, CPU seconds of the whole process (the machine was
heavily loaded by other jobs, so these are higher than an idle machine gives, and wall time was
up to 10 times the CPU time):

| Rule shape | S | rules | measured | per rule | model, per rule |
| --- | --- | --- | --- | --- | --- |
| `p.a:not(.zN):nth-child(2n+N) + p` | 9 500 | 100 | 3.1 s | 31 ms | 38 ms |
| `p.a:not(.zN):nth-child(2n+N) + p` | 4 000 | 100 | 0.6 s | 6 ms | 16 ms |
| `p:nth-child(2n+N) + p` | 9 500 | 100 | 3.0 s | 30 ms | 38 ms |
| `p.a:not(.zN) + p` (no nth) | 9 500 | 200 | 6.4 s | 32 ms | 38 ms |
| the same | 4 000 | 200 | 1.2 s | 6 ms | 16 ms |
| the same | 2 000 | 200 | 0.37 s | 1.9 ms | 4 ms |
| the same | 1 000 | 2 000 | 0.88 s | 0.4 ms | 0.6 ms |
| `p.a:not(.zN) + p + p + p` | 9 500 | 50 | 3.9 s | 76 ms | 113 ms |
| `p:has(+ .zN)` / `p:not(.zN + p)` | 9 500 | 100 | 2.7 s / 2.6 s | 26 ms | 38 ms |
| `:is(p.a:nth-child(2n+N)) + p`, `p:not(:nth-child(2n+N)) + p` | 9 500 | 50 | 1.4 s | 26 ms | 38 ms |
| `p:has(+ p:nth-child(2n+N))` | 9 500 | 50 | 2.1 s | 38 ms | 38 ms |
| `p.a:nth-child(2n+N)` | 9 500 | 2 000 | 2.1 s | 1.0 ms | 1.4 ms |
| the same | 1 000 | 2 000 | 0.4 s | 0.17 ms | 0.16 ms |
| `p.a:nth-last-child`, `:nth-of-type`, `:nth-last-of-type` | 9 500 | 400 | 0.5 s each | 1.2 ms | 1.4 ms |
| `p:is(.zN_0, ... .zN_99)` | 9 500 | 300 | 1.2 s | 3.5 ms | 4.8 ms |
| `p.a:not(.zN)` (plain, every `p` matches) | 9 500 | 8 000 | 0.24 s | 0.01 ms | 0.17 ms |
| the same | 9 500 | 30 000 | 1.4 s | 0.04 ms | 0.17 ms |
| `.zN ~ p` | 2 000 | 100 | 69 s | 690 ms | 960 ms |
| 6 000 framework-style rules (class, descendant, child, `:not`, list, `+`) | 2 000 to 12 000 elements | 6 000 | 0.06 to 0.23 s | - | - |

Per rule, the model is never below the measurement, and for the cheap shapes (plain classes,
framework sheets) it is several times above it, on purpose: a hostile sheet is made of the
expensive shape, and a real one is made of the cheap ones. The `:nth-last-*` and `:nth-of-type`
forms, `:nth-child(n of S)` and `:first-of-type`, `:last-of-type`, `:only-of-type`,
`:first-child`, `:last-child` are not measured to be cheap, and `:first-child`, `:last-child`,
`:only-child` are charged by the second estimate alone: see "The estimate by name" below. The earlier table of `~` costs (4.1 s at 4 000 siblings for `.nm ~ p`,
and so on) still holds and is what the 240 and 640 come from.

What the default admits, each built and measured at the largest size the estimate lets through
(S = 9 500 siblings, `resolve`, same loaded machine):

| Rules | Count admitted | Wall | CPU |
| --- | --- | --- | --- |
| `p.a:not(.zN) + p` | 63 | 2.6 s | 1.3 s |
| `p.a:not(.zN):nth-child(2n+N)` | 1 402 | 1.0 s | 0.8 s |
| `p:is(` 100 items `)` | 504 | 1.5 s | 1.4 s |
| `p.a:not(.zN)` | 14 428 | 0.5 s | 0.16 s |
| `.zN ~ p` at S = 2 000 | 2 | 1.4 s | 1.2 s |

These are the shapes the estimate covers: `~`, `+`, `:nth-*` and `:is` (through the token
count). The slowest of them admitted measured about 2.6 s of wall time here. This
estimate does not cover the structural pseudo-classes (`:first-child`, `:last-child`,
`:only-child`), `:has()` with any relative selector, or `:not()` around them; the next
subsection does. It refuses the attacks it models: the 25-byte `p:has(~ p ~ p)` at 9 500 siblings, 500
rules of the nth-child shape (and 100, and 20 000) over 9 500 siblings, and 8 000 `nth-child`
rules (each asserted by the estimate, not by a clock, in `hardening_work_*`). The six pattern_lab pages have an estimate
of 0 to a few million; the legitimate heavy pages in the tests are admitted: 2 000 list items with
`li + li`, `:nth-child`, `:has(> a)`, `h1 ~ p`; 300 siblings with 40 `~` rules; 118 cells with 14
`:has(~ ...)` rules; a 6 000-rule framework sheet over 2 000 elements (estimate about 0.6e9);
and a 5 000-paragraph article with 300 rules, ten of them `+` (about 0.2e9).

##### The estimate by name

The terms above charge a rule against every element. That is too little for a hostile sheet: they
left out `:first-child`, `:last-child`, `:only-child`, `:has()` and the depth of the tree, and
100 KB of such rules kept the thread for minutes (`p.a:last-child:not(.zN)`: 10 930 rules
admitted, about 150 s; `p:has(> p.zN)`: over 400 s). Raising them would have refused ordinary
pages. So a second estimate runs next to the first, and a document must pass both
(`engine/rule_cost.rs`, `engine/rule_reader.rs`, the same limit and the same error).

It uses what Stylo does: a rule is filed under the last compound of its selector, by id, else
class, else tag, and is only tried on the elements that carry that name. The estimate counts
those elements, so a rule for a name the page does not use costs nothing, and the others can be
charged what they cost:

| What a rule does | Charged, in nanoseconds | Why |
| --- | --- | --- |
| is tried on an element | 60, and 30 for each simple selector | 47 measured for `p` when each element has a class of its own. The older measurements used identical elements, which share one style, and came out up to 13 times lower |
| `:nth-*`, `:*-of-type`, `[attr]`, `:empty`, `:lang()` | 120 | 40 to 115 measured |
| looks at a neighbour: `+`, `:first-child`, `:last-child`, `:only-child` | 150 + 0.4 x the parent's children | Blitz finds an element's neighbour by searching the parent's child list for the element |
| walks the siblings: `~` | for each sibling 80 + 0.08 x the children, more with a neighbour test on its left | 115 at 1 000 siblings, 260 at 3 000 |
| climbs: anything left of a descendant combinator | its cost, and 40, x the depth of the tree | 67 for each ancestor for `.a:not(.a) p`, 300 for an `:is()` of eight classes |
| searches: `:has()` | 400 for each element, and the inner selector's cost and a neighbour step for each element searched | also about 43 bytes for each rule and element |

Everything that is not known to be cheap is charged as dear: a pseudo-class the reader does not
know counts as a look at a neighbour. A nested rule is charged for its parent too.

Every shape that measured over 0.05 s was charged at least 1.15 times what it cost (110 cases,
Linux x86-64, CPU time of a release build, elements with and without a class of their own, up to
100 levels deep). Shapes the first estimate did not know about, over siblings with a class each:

| Rules | Document | Measured | First estimate |
| --- | --- | --- | --- |
| 1 x `p:has(~ .q ~ p)` | 500 siblings | 4.7 s (over 45 s at 1 000) | 0.3 s |
| 1 x `div:has(p.a:not(.a):not(.zN))` | 9 000 siblings, 100 levels down | 2.5 s | 0 |
| 300 x `.a:not(.a) p.a:not(.zN)` | the same | 18 s | 0.1 s |
| 3 000 x `p.a:not(.zN)` | 9 500 siblings | 4.2 s | 0.5 s |

What the default admits now, each at about the largest rule count that fits, timed on a machine
that other programs kept busy:

| Rules | Document | CPU |
| --- | --- | --- |
| 1 403 x `p` | 19 000 siblings | 4.1 s |
| 7 x `.a:is(` eight classes `) p.a:not(.zN)` | 9 000 siblings, 100 levels down | 3.9 s |
| 1 403 x `p.a:not(.zN)` | 9 500 siblings | 3.5 s |
| 3 x `div:has(p.a:not(.a):not(.zN))` | 9 000 siblings, 20 levels down | 3.3 s |
| 5 x `p.a:not(.a) ~ p:not(.zN)` | 1 500 siblings | 3.1 s |
| 60 x `p.a:last-child:not(.zN)` | 9 500 siblings | 2.6 s |
| 55 x `p:has(> p.zN)` | 9 500 siblings | 0.8 s |

Bootstrap 5.3, Bulma 1.0, Foundation 6.8 and GitHub's Markdown sheet, on generated pages of up
to about 6 500 elements that use their class names, on tables of 2 000 rows and on articles of
4 000 paragraphs, all come to 0.54 s or less in this estimate. The first estimate is what
refuses some of those pages (a 1 000-paragraph article with Bootstrap is 8 s to it, and
resolves in 0.04 s), because it charges a `~` rule whether or not the page has the name.

The elements are counted after the parse, and again at a `resolve` when an element, a class or
an id changed. So a change that makes a held stylesheet too dear is refused by the next
`resolve` and not by the call that made it, and undoing it puts the document right. The tests are
`hardening_rules_*`.

**This is an estimate and not a proof.** It was fitted to the shapes above on one machine and
bounds those. A selector shape nobody has measured may be missing, the same document costs more
on a slower machine, and a debug build is much slower than the release build measured. The
charge for `~` and for a sibling combinator is per rule, so a page with thousands of siblings
and a few legitimate `~` rules can be refused (a 5 000-paragraph article with one `h2 ~ p` rule
is: 6e9); raise `Limits::max_selector_work` for content you trust. It does not model custom
property chains, huge `calc()` trees, animation counts or anything else nobody measured.
**Hosts must still run untrusted documents on a worker thread, and for fully hostile input in a
process they can kill.**

The host must treat a hostile document as able to take seconds of one core, and must not
parse or lay it out on its UI thread. Build the `EngineDocument` on a worker thread (it is
not `Send`, so it cannot move there afterwards) with a large stack (see below), and for fully
hostile input run it in a separate process that the host can kill. **T27 (the security review)
owns the CPU-time decision**: a work budget or a watchdog needs a hook Blitz does not have.

#### `<iframe>` documents

blitz-dom 0.3.0-beta.4 attaches a sub-document to an `<iframe>` but never fills it. The engine
adapter configures no `HtmlParserProvider`, so Blitz parses the `srcdoc` text (and any page a
loader returns for `src`) with its dummy provider, which returns an empty document. Setting
`srcdoc` after the parse through `set_attribute` reaches the same provider. The parent's
`resolve` does not run a sub-document's cascade anyway: a `srcdoc` holding 9 500 siblings and
2 000 nth-child rules resolved in 0.3 ms. The cost of a sub-document's cascade is therefore not
a residual in this Blitz version, and `hardening_srcdoc_subdocument_is_never_populated` fails
if that changes. The pre-scan still reads a `srcdoc` value as a nested document, because it
cuts the unresolvable URLs inside it and counts its nodes, and it adds the nested `<style>`
work to the parent's estimate (harmless and conservative). **T27 must re-check this when Blitz
is upgraded** (beta.5 and beta.6 are in the registry): if sub-documents get populated, the
estimate has to count their sibling runs and elements.

### Stack

The tree is walked recursively by Stylo and Taffy, so nesting depth costs stack, and a stack
overflow aborts the process: `catch_unwind` does not see it.

Measured in release builds, `from_html`, `resolve` and `layout_snapshot` on a thread with the
given stack, 19 nesting shapes at each depth (nested `div`, flex, grid, float, table, fixed
table, inline-block, absolute, `ul`/`li`, `b`/`i`, column flex, `fieldset`, `details`, mixed
flex/grid/float, inline text, multicol, positioned with overflow, transform):

| Stack | Depth that all shapes survived | First failure |
| --- | --- | --- |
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
- **Numbers past float layout.** See "What the rewriters change". The clamp bounds one number
  at a time. Products of bounded numbers (`em` times a large `font-size`, `zoom` times a length,
  a `calc()` that multiplies, nested negative margins) can still reach Parley's assertion, and
  containment remains the backstop.
- **Rules times elements is modelled, not proved.** The estimate charges every selector token,
  every `:nth-*` selector and every sibling combinator against the element count (see "The
  selector-work estimate"), so 8 000 `nth-child` rules over 9 500 siblings (9 to 11 s) and
  thousands of `+` rules are refused. What it cannot see is a shape that was not measured, a
  rule count the plain term under-charges for a machine slower than this one, and the cost of
  features other than selectors (custom property chains, large `calc()` trees, many animations,
  `@container` and `@layer` fan-out). T27 should sweep those.
- **Sub-documents.** `<iframe srcdoc>` and `<iframe src>` documents are empty in blitz-dom
  0.3.0-beta.4 and are never styled (see "`<iframe>` documents"). Their `<style>` weight is
  counted for `srcdoc` and not for a page a loader returns for `src`; neither matters while the
  sub-document stays empty.
- **Loaded stylesheets and pages are rewritten, not only checked.** The bytes a loader returns
  go through the same scans, and what Blitz receives is the cleaned text (`Admitted` in
  `admission.rs`). A stylesheet or page that is not valid UTF-8 is left alone; Blitz drops
  such a stylesheet and decodes such a page with replacement characters.
- **Host mutation.** `append_element`, `append_text`, `set_text` and `remove` keep a node
  count and are held to `max_node_count` and `max_dom_depth`; `set_attribute` holds `style`
  to `max_inline_style_bytes`, rejects a URL attribute that does not resolve, and clamps a
  length attribute Blitz reads (`width`, `rows`, ...) like the source scan (and
  `set_style_property` holds its value to the same size and clamps its numbers); the text set
  or appended under a `<style>` element is scanned as CSS like `add_stylesheet`, so it cannot
  get past the stylesheet, selector, nesting, rule and selector-work limits that way, and
  `append_element` is refused when one more sibling or element would put the estimate over
  `max_selector_work`. Replacing the text of a `<style>` element swaps its weight; removing a
  node or a `<style>` element does not lower the tally, so the estimate stays an upper bound on
  a document that changes. The node count starts from the parsed tree and is not recounted:
  Blitz creating nodes of its own during a mutation is not seen.
- **Geometry after a change.** `rect_of`, `layout_snapshot` and `node_at_point` read layout,
  and Blitz panics when asked for the box of a node it dropped (`remove(span)`, then
  `rect_of(sibling)` poisoned the document). `remove`, `append_element`, `append_text` and
  `set_text` now mark layout stale, and those three queries return
  `EngineError::NeedsResolve { operation }` until the next `resolve` or `flush_styles`. The
  document is not poisoned. A change that keeps the tree (a class, an attribute, an inline style)
  does not need a resolve to be queried, and a freshly parsed document answers with empty boxes
  as before.
- **The `cargo test` filter.** The tests are selected by name (`hardening`). The memory test is
  its own test binary because it swaps the global allocator. No assertion in the suite is on
  elapsed time, except hang guards of 60 s or more (`hostile.rs`, `svg.rs`, `layout.rs`, and the
  two FIFO guards in `loader/tests.rs`) and the ratio test in `incremental.rs`, which requires
  the median of 7 incremental resolves to be 10 times below the median of 7 full builds.
- **Dev tools.** `crates/sparklemotion/examples/probe_hostile.rs` (one-line documents that used to crash
  the process) and `probe_sweep.rs` (CSS and table values that reached an abort) are probes for
  a person to run, not tests: `cargo run -p sparklemotion --example probe_hostile --features document`.
  Both need the `document` feature, so `--no-default-features` builds skip them.

## The CSS shim (T17) and the final review (T27)

- The shim (`docs/css-shim.md`) reads untrusted CSS with the `cssparser` tokenizer, never
  panics, recurses at most 64 blocks deep (blocks it does not enter are read iteratively inside
  `cssparser`), and caps rewrites and rules. It enforces `max_css_input_bytes` (an error) and
  `max_css_rewrites` (the rest passes through, with a warning). Its output is measured again:
  stylesheets go through the CSS scan after the shim, and a rewritten `style` attribute is held
  to `max_inline_style_bytes` again. A rewrite adds at most about 16 bytes.
- The shim never touches `url()` and introduces no network or file path. It only renames
  pseudo-classes and properties, replaces `@supports`/`@media` leaves with fixed text, and
  removes `@starting-style` and `@container` rules.
- T27 should re-run the corpus, check this page against the code (the defaults are asserted in
  `hardening_limits_defaults_are_the_documented_values`), and close the `Planned` section of
  `SECURITY.md`. What it has to decide or check:
  - **A CPU-time policy.** `max_selector_work` is an estimate for the shapes that were measured.
    Whether a work budget, a watchdog or "worker thread and killable process" is the answer
    for the rest is T27's. The shapes T07 left out are charged now
    (see "The estimate by name"). Left are unmeasured selector shapes, `calc()`
    and custom-property trees.
  - **Stack and `panic = "abort"` guidance for hosts.** A stack overflow aborts, and a host with
    `panic = "abort"` gets no containment. When Blitz panics inside a destructor while an earlier
    panic unwinds, the second panic aborts the process even without `panic = "abort"`
    (seen once in 150 debug runs of the property test before the comment bug was fixed). The
    host guidance should say which profile settings and which stack size it requires.
  - **Soundness of the containment.** The flag that marks a panic as contained is thread-local
    (`CONTAINED` in `guard.rs`), so a panic on a rayon worker Stylo spawns, or on any other
    thread, is not attributed to the engine call. Fontique keeps font state that is global to
    the process, and a panic that unwinds through it may leave that state half-updated for the
    next document. Neither has been tested.
  - **Scan/parser disagreements still known.** Long property runs (`PROPTEST_CASES=50000 cargo test --release -p sparklemotion --features document --lib
    hardening_prop_random_html`, about 25 to 35 minutes) found a new one on most iterations, and
    each one before the cut-off was fixed with a regression test. The generators now emit a wide
    mix of raw-text, foreign-content and comment syntax, so more probably exist. Two are left
    open when T07 stopped. Both are contained (`EnginePanic`, not an abort), and their seeds are
    not kept in `proptest-regressions/` so that the suite stays green. A foreign element's end
    tag can close an HTML element opened before the foreign root, which the scan does not
    track: `<div><math></div><textarea><img src='http://['>...<link rel=stylesheet
    href='\\host\share\a.css'>` (the `</div>` leaves `math`, so the `textarea` is RCDATA). And:
    `<select><option><!-- <!--><div><?<div><svg><style></div><![CDATA[<textarea><link
    rel=stylesheet href='\\host\share\a.css'>`. T27 should rerun the long run, fix what it
    finds, and decide whether a disagreement that is only ever contained needs a fix at all.
  - **The clamp matrix.** Every length property against every unit against every container
    (`font-size` x `em`, `zoom` x length, `calc()`, nested margins): only the cases found so far
    are tested and clamped.
  - **Sub-documents.** Re-check on every Blitz upgrade whether `<iframe srcdoc>` is populated
    and styled (`hardening_srcdoc_subdocument_is_never_populated` fails when it is). beta.5 and
    beta.6 exist in the registry.
  - **Unmodelled cost.** Custom property chains, `calc()` trees, animations and `@container`
    fan-out are not in the estimate.
  - **The corpus.** Re-run the six pattern_lab pages, the matrix, the memory test and the
    property tests (three runs, they must not flake; one 50 000-case run of the HTML test) against
    the final dependency versions.
