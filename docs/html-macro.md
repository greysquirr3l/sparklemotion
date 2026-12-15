# html! native mode

`html!` in native mode follows the gpui_html proposal (zed-industries/zed
discussion 62629). It lowers HTML-like syntax to GPUI's fluent builder calls.
There is no virtual DOM, no CSS runtime and no method registry: rustc decides
whether each method call is valid.

The macro lives in `crates/sparklemotion_macros` (parser and lowering, no GPUI
dependency). Runtime support (`keyed`, `scoped`, `NamespaceElement`) lives in
`crates/sparklemotion/src/adapters/primary/html`. Generated code reaches GPUI through
`::sparklemotion::__gpui`, so a crate that renames its `gpui` dependency still works.

## Lowering

| Input | Output |
| --- | --- |
| `<div>` | `gpui::div()` |
| `<svg path="..">` | `gpui::svg()` (leaf) |
| `<img source={v}>` | `gpui::img(v)` (leaf, `source` required) |
| `<text>"s"</text>`, `<text>{e}</text>` | `gpui::text!(..)`; an `id` attribute becomes `text!(id = .., ..)` |
| `<@{e}>..</@>`, `<@{e} />` | `e` with attributes and children applied, wrapped in `scoped(..)` |
| `flex` | `.flex()` |
| `w={v}`, `w="lit"` | `.w(v)` |
| `w(a, b)` | `.w(a, b)` |
| `key={v}` | `keyed(v, element)` |
| `"literal"` child | `gpui::text!("literal")`, id derived from the source location |
| `{expr}` child | `IntoElement::into_any_element(expr)` |
| `{if c { .. } else { .. }}` | `if c { extend.. } else { extend.. }` |
| `{for p in it { .. }}` | `for p in it { extend.. }` |

Attributes keep source order. Methods that only exist on the concrete element
come before `id`; `StatefulInteractiveElement` methods such as `on_click` come
after it. The macro does not reorder them.

Children are added with `ParentElement::extend(&mut el, once(child.into_any_element()))`.
The root keeps its concrete type (`Div`, `Stateful<Div>`, `Svg`, `Img`,
`NamespaceElement<_>`); erasure happens only at the child boundary.

The root block opens with `use ::sparklemotion::__gpui::prelude::*;`, so attribute
methods resolve without the caller importing the GPUI traits. The glob also
brings in the prelude's other items, such as `FluentBuilder`. Inside that block
the macro wraps the root element in a second, nested block that holds the
`let mut element = ..;` binding and the `extend` calls. The proposal's
illustrative expansion has a single block; the snapshots show the real shape.

## Diagnostics

Each points at the offending span. All are pinned in `crates/sparklemotion/tests/ui`.

- empty input, multiple roots, fragments (`<>`)
- unknown intrinsic tag (suggests `<@{expr}>`)
- mismatched, missing or stray closing tags; a tag never ended with `>`
- children on `svg` and `img`
- missing, duplicate or valueless `img` `source`
- `text` without exactly one literal or braced child
- duplicate `id` or `key`
- `class` and `style` in any form (CSS belongs to document mode)
- malformed attributes (missing value, bare identifier value, hyphenated name,
  more than one expression)
- `if` and `if let` without `else`
- malformed dynamic tags

Type errors, including `on_click` before `id` and unknown methods, are left to
rustc.

## Notes on the proposal text

The proposal summary specified the grammar above but gave no code listing for
some forms. Where it was silent, the macro accepts a superset and never
changes the meaning of a proposal form:

- `name="literal"` (and numeric literals) are accepted as sugar for
  `name={"literal"}`.
- `key` is accepted on every tag, not only dynamic ones.
- `if` chains with `else if` are accepted.
- `{for pat in iter { .. }}` accepts any pattern.
- A braced child whose first token is `if` or `for` is control flow. A plain
  Rust `if` expression that yields an element must be wrapped in a block or
  call, for example `{(if a { x } else { y })}`.

## Open questions and chosen answers

The proposal lists six open questions without answers. The answers below are
the proposal's initial design, as taken by this implementation.

1. **Macro name: `html!`, `ui!` or `view!`?** Chosen: `html!`. Document mode
   (T16) builds on the same name. If upstream picks another name, add a
   re-export in `sparklemotion` (`pub use sparklemotion_macros::html as ui;`); the parser and
   lowering do not change.
2. **Should `if` without `else` produce zero children?** Chosen: no. `else` is
   required, and the error says to write `else {}`. If upstream allows a
   missing `else`, the parser drops the check in `parse/children.rs` and the
   lowering emits an `if` without `else`; no runtime change.
3. **Automatic source scope for dynamic tags, or explicit `key`/`scoped`?**
   Chosen: automatic. An unkeyed `<@{expr}>` lowers to `scoped(expr)` using the
   caller location. If upstream requires explicit scopes, an unkeyed dynamic
   tag becomes an error and `scoped` stays available as a function.
4. **Accessibility ids for bare string expressions?** Chosen: only string
   literals and `<text>` get a `text!` id. `{expr}` children go through
   `IntoElement` unchanged (Strings stay inaccessible). If upstream extends
   this, the `{expr}` lowering wraps string-typed expressions; that needs type
   information, so it would move to a runtime helper.
5. **Generalise `id` reordering through metadata, or keep it special-cased?**
   Chosen: no reordering at all. Attribute order is source order and rustc
   reports a misplaced `on_click`. If upstream adds reordering, `lower.rs` can
   sort attributes by a small table (concrete-only, `id`, stateful-only).
6. **Version `gpui_html` with GPUI, or independently?** Chosen: independent
   versions; `sparklemotion` and `sparklemotion_macros` are `0.1.0` and pin GPUI exactly through
   the `gpui-pre` family. If upstream aligns versions, only the manifests
   change.

## Tests

- `crates/sparklemotion_macros/src/tests.rs` and `snapshots/`: expansion snapshots for
  each syntax form (`SPARKLEMOTION_BLESS=1` rewrites them).
- `crates/sparklemotion/tests/html_compile_fail.rs` and `tests/ui/`: trybuild
  diagnostics. Regenerate `.stderr` files with `TRYBUILD=overwrite` on the
  pinned toolchain (1.100.1).
- `crates/sparklemotion/tests/html_proposal_examples.rs`: every code example from the
  proposal with the `html!` input copied verbatim (only free variables and a
  test-local `Button` are supplied), compiled and rendered headlessly. The
  proposal's hand-written "Expansion model" block is compiled there too.
- `crates/sparklemotion/tests/html_conformance.rs`: each form compiled and rendered in
  GPUI's headless test window.

## Deviations from the proposal's expansion model

The proposal says its expansion is "conceptual". These are the places where
the generated tokens differ from it, and why.

- Paths go through `::sparklemotion::__gpui` instead of `::gpui`, so a renamed `gpui`
  dependency still works. The block opens with `use ::sparklemotion::__gpui::prelude::*;`
  as in the proposal.
- The proposal says the macro resolves the facade's actual Cargo dependency
  name, which would support a renamed facade dependency. This implementation
  does not: `lower.rs` hardcodes `::sparklemotion::...` paths and `sparklemotion_macros` has no
  dependency-name resolution (no `proc-macro-crate`). A crate that renames its
  `sparklemotion` dependency fails to compile the macro output, so renaming `sparklemotion` is
  unsupported. Renaming `gpui` works, because every GPUI path goes through
  `::sparklemotion::__gpui`.
- The output wraps the root in a nested block inside the prelude block. The
  proposal's expansion model shows one block. The
  `proposal_expansion_model_input` snapshot records the output for the
  proposal's `<div flex>` conditional example, and the hand-written model in
  `html_proposal_examples.rs` is kept only as a semantic reference.
- The element binding is named `element` with a hygienic (mixed-site) span, so
  it cannot capture or shadow a user variable of the same name.
- `keyed(key, element)` and `scoped(element)` take any `IntoElement` and wrap
  its `Element`, instead of requiring `Element`. The proposal's
  `<@{Button::new("save")} ...>` example needs this because a `RenderOnce`
  component is `IntoElement` but not `Element`. The wrapper is generic over the
  inner element rather than holding an `AnyElement`, so no boxing is added.
- `scoped` is no longer a `const fn` (it calls `into_element`).

# html_document! (document mode)

Document mode is a second macro, `html_document!`, so the native `html!` keeps the
proposal's semantics exactly. Both share one parser (`crates/sparklemotion_macros/src/parse`):
a `Mode` flag widens names, allows `class`/`style`, ends void elements at `>`, and takes
several top-level nodes. `if`/`for` and braced children are the same grammar. Lowering is
separate (`lower_document.rs`). The macro and `css!` are exported from `sparklemotion` under the
`document` feature.

The input is the content of `<body>`. It evaluates to a `DocumentTemplate`: plain data
(`domain::template`) with `&'static str` for literals and owned strings for bound values.
There is no HTML string in between: `application::patch_template` writes the tree into the
engine through a one-method port (`TemplateDom`), so every template node knows its document
node.

| Input | Meaning |
| --- | --- |
| `<p class="a">"text"</p>` | element, static attribute, text |
| `<my-card>`, `data-id={v}`, `aria-label="x"` | hyphenated names |
| `<br>`, `<input ..>`, `<img ..>` | void elements end at `>`; `<br />` also works |
| `disabled` | present, empty |
| `checked={bool}`, `title={Option<T>}` | written or left off (`AttributeValue`) |
| `value={x}` | any string or number |
| `{expr}` child | text (strings, numbers, `char`), another template, `Vec`/`Option` of those (`TemplateChild`) |
| `on:click={handler}` | Rust handler on that element; also `submit`, `input`, `change`, `dragstart`, `dragover`, `drop` |
| `{if ..}`, `{for ..}` | fragments; a branch change replaces the branch |
| `{for t in ts { <li key={t.id}>..</li> }}` | keyed list: items matched by key and moved when reordered (their nodes, state and focus kept) |
| `<style>"css"</style>`, `style="decls"`, `css!("css")` | checked for syntax errors at compile time |
| `<@{view} />` | a native GPUI view in a `<gpui-view>` slot that CSS lays out |

## Updates

`HtmlDocument::from_template` mounts a template; `HtmlDocument::patch(template)` compares
the new evaluation with what is mounted and writes only the differences (changed text,
changed or removed attributes, replaced branches, list items added or removed at the end),
returning `PatchStats`. `HtmlDocument::bind(&entity, render)` is the typed handle: it renders
from the entity's state, patches on every `notify`, keeps the state alive with the document,
and its `Binder::listener` makes handlers that update the state. Node handlers are replaced
wholesale after each patch, since the engine reuses ids of removed nodes.

Elements are created through `EngineDocument::insert_element`/`insert_text`, which take all
attributes at once (as the HTML parser creates elements, so a control's `type` and `value`
are there when Blitz sets it up) and apply the same checks, CSS shim and limits as
`set_attribute`/`append_*`.

## Native views in slots

A document can reserve a CSS-laid-out box for a live GPUI view. The element is
`<gpui-view name="..">`; the view is mounted under that name with
`HtmlDocument::mount(name, view, cx)`, and it paints in the box, at its place in the
document's paint order. `mount_with_size` also reports the size the view wants, which sizes
the box until author CSS sizes it otherwise. `<@{view} />` in a template does the same in
one step: it lowers to a `<gpui-view>` slot named after the view's entity.

The view inherits the clips around the slot and the opacity of the groups it sits in, and
it takes clicks and focus there: a click on the view does not also reach the document,
while the wheel still scrolls the document under it. What it does not inherit: transforms
(the view is drawn upright at the slot's transformed box), filters, blend modes and masks.
A view never paints into a raster: in a group that is rasterised (a backdrop filter, say),
it paints above the group, so the content stacked above it in that group is under the view
rather than over it.

## Diagnostics

Errors: CSS syntax errors in `<style>` literals, `style` literals and `css!` (unclosed or
mismatched brackets, unclosed strings and comments, a rule without a block, a declaration
without `:` or value, bad strings and URLs), `<html>`/`<head>`/`<body>`/`<script>`, upper-case
tag names, unknown `on:` events, `on:x` without a handler, duplicate attributes, `key` anywhere but the element a `for` repeats,
dynamic tags and the call form, non-text children of `<style>`, `<textarea>` and `<title>`.
CSS errors name their `file:line:column` (see Limits).

Warning: a tag that is not an HTML element (nor a lower-case SVG element) and has no hyphen.
A proc macro cannot raise a warning on stable Rust, so the expansion uses a deprecated
constant at the tag's span; `#![deny(deprecated)]` turns it into an error
(`tests/ui_document/fail_unknown_tag.rs`).

Warning: a property name the engine does not know (`colr: red`, with "did you mean `color`?"),
in `<style>` literals, `style` literals and `css!`. Custom properties and vendor-prefixed names
pass. The names come from `crates/sparklemotion_macros/src/css_properties.rs`, generated from Stylo's
property table, the CSS shim's and a short list of standard properties neither compiles; the
test `css_property_list_of_the_macros_matches_the_engine` fails when it drifts (rewrite with
`SPARKLEMOTION_BLESS=1`), and `golden_pages_use_only_known_properties` holds the check to zero warnings
on the golden pages. Values are not checked: that needs the engine, which a proc macro cannot
link.

## Limits

- A `for` without `key` patches by position: removing the first item rewrites the others and
  removes the last. With `key={..}` on the element it repeats, items are matched by key; the
  items that keep their relative order (the longest increasing run) stay, the rest are moved
  (`EngineDocument::move_node`, which keeps the node in the document).
- CSS errors and warnings underline the whole literal: pointing inside a string needs
  `Literal::subspan`, still nightly-only (rust-lang/rust#54725). The message names the exact
  `file:line:column` instead (read with the stable `proc_macro::Span::line`/`column`/`file`,
  Rust 1.88), which terminals and editors make clickable. A non-raw string
  with escapes cannot be mapped exactly, so its messages name the line and column within the
  string.
- Inline `<svg>` is drawn by Sparklemotion, not Blitz (whose SVG support reads local files named by
  `<image href>`; see `docs/security.md`). Write SVG names in lower case (`viewbox`,
  `<lineargradient>`): the engine restores the capitals SVG needs when it draws. Document CSS
  does not style the inside of an `<svg>`; `<style>` inside it and `currentColor` do.
- A failed patch (an engine limit, a refused attribute value) empties the body and the next
  patch mounts the template afresh.
