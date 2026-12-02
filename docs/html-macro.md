# html! native mode

`html!` in native mode follows the gpui_html proposal (zed-industries/zed
discussion 62629). It lowers HTML-like syntax to GPUI's fluent builder calls.
There is no virtual DOM, no CSS runtime and no method registry: rustc decides
whether each method call is valid.

The macro lives in `crates/ohmy_macros` (parser and lowering, no GPUI
dependency). Runtime support (`keyed`, `scoped`, `NamespaceElement`) lives in
`crates/ohmy/src/adapters/primary/html`. Generated code reaches GPUI through
`::ohmy::__gpui`, so a crate that renames its `gpui` dependency still works.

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

The root block opens with `use ::ohmy::__gpui::prelude::*;`, so attribute
methods resolve without the caller importing the GPUI traits. The glob also
brings in the prelude's other items, such as `FluentBuilder`. Inside that block
the macro wraps the root element in a second, nested block that holds the
`let mut element = ..;` binding and the `extend` calls. The proposal's
illustrative expansion has a single block; the snapshots show the real shape.

## Diagnostics

Each points at the offending span. All are pinned in `crates/ohmy/tests/ui`.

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
   re-export in `ohmy` (`pub use ohmy_macros::html as ui;`); the parser and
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
   versions; `ohmy` and `ohmy_macros` are `0.1.0` and pin GPUI exactly through
   the `gpui-pre` family. If upstream aligns versions, only the manifests
   change.

## Tests

- `crates/ohmy_macros/src/tests.rs` and `snapshots/`: expansion snapshots for
  each syntax form (`OHMY_BLESS=1` rewrites them).
- `crates/ohmy/tests/html_compile_fail.rs` and `tests/ui/`: trybuild
  diagnostics. Regenerate `.stderr` files with `TRYBUILD=overwrite` on the
  pinned toolchain (1.100.1).
- `crates/ohmy/tests/html_proposal_examples.rs`: every code example from the
  proposal with the `html!` input copied verbatim (only free variables and a
  test-local `Button` are supplied), compiled and rendered headlessly. The
  proposal's hand-written "Expansion model" block is compiled there too.
- `crates/ohmy/tests/html_conformance.rs`: each form compiled and rendered in
  GPUI's headless test window.

## Deviations from the proposal's expansion model

The proposal says its expansion is "conceptual". These are the places where
the generated tokens differ from it, and why.

- Paths go through `::ohmy::__gpui` instead of `::gpui`, so a renamed `gpui`
  dependency still works. The block opens with `use ::ohmy::__gpui::prelude::*;`
  as in the proposal.
- The proposal says the macro resolves the facade's actual Cargo dependency
  name, which would support a renamed facade dependency. This implementation
  does not: `lower.rs` hardcodes `::ohmy::...` paths and `ohmy_macros` has no
  dependency-name resolution (no `proc-macro-crate`). A crate that renames its
  `ohmy` dependency fails to compile the macro output, so renaming `ohmy` is
  unsupported. Renaming `gpui` works, because every GPUI path goes through
  `::ohmy::__gpui`.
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
