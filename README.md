# Sparklemotion

<table align="center">
  <tr>
    <td align="center">
      <img src="https://raw.githubusercontent.com/greysquirr3l/sparklemotion/refs/heads/main/assets/hero-mark.svg" alt="Sparklemotion logo" width="128" height="128">
    </td>
  </tr>
  <tr>
    <td align="center">
      <a href="https://github.com/greysquirr3l/sparklemotion">GitHub</a> | <a href="https://crates.io/crates/sparklemotion">crates.io</a> | <a href="https://docs.rs/sparklemotion">docs.rs</a>
    </td>
  </tr>
</table>

Desktop UI for Rust, from HTML and CSS, painted by GPUI.

There are two ways to write the interface, and an app can mix them.

**Native mode.** An `html!` macro writes GPUI elements in HTML-like syntax. It
lowers to GPUI's builder calls at compile time: there is no virtual DOM, no CSS
runtime and no method registry, so the compiler decides whether every call is
valid.

**Document mode.** Real HTML and real CSS, laid out by a Rust engine (Blitz's DOM
and layout, Stylo's cascade, Parley's text) and painted by GPUI. A document is a
GPUI element, so it sits beside native elements in the same frame, and it can hold
a live GPUI view in a slot that CSS lays out.

## The names

The project is Sparklemotion. The library crate is `sparklemotion`, the macro
crate is `sparklemotion_macros` and the conformance harness is
`sparklemotion_conformance`. The macros expand to `::sparklemotion::…` paths, so
the library crate cannot be renamed without changing the expansion with it.

## A document in a window

```rust
use gpui::{App, Bounds, WindowBounds, WindowOptions, px, size};
use sparklemotion::adapters::primary::document::HtmlDocument;

const APP_ID: &str = "io.github.greysquirr3l.sparklemotion";
const WINDOW_TITLE: &str = "Sparklemotion";

const PAGE: &str = r#"<!doctype html>
<html>
  <body>
    <main>
      <h1>Hello from Sparklemotion</h1>
      <p>The engine laid this page out and GPUI painted it.</p>
    </main>
  </body>
</html>"#;

const STYLE: &str = r"
html, body { margin: 0; }
body { font: 15px/1.5 system-ui, sans-serif; padding: 24px; }
h1 { font-size: 24px; margin: 0 0 8px; }
";

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        let page = HtmlDocument::new(PAGE, STYLE, cx).expect("the document parses");
        let bounds = Bounds::centered(None, size(px(800.0), px(520.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                app_id: Some(APP_ID.to_string()),
                ..Default::default()
            },
            |window, cx| {
                window.set_window_title(WINDOW_TITLE);
                cx.new(|_| page)
            },
        )
        .expect("the window opens");
        cx.activate(true);
    });
}
```

The full example, with native elements around the document and the error handling
it deserves, is `crates/sparklemotion/examples/document_basic.rs`.

### The class and the title

An app should set both, or the compositor cannot tell one window from another:

* `app_id` is the window's application identifier. On Wayland it is the toplevel
  `app_id`, which the compositor reports as the window's class (Hyprland shows it
  as `class:`). Window rules match on it, so `windowrule float, class:^(…)$` only
  finds a window whose app sets one.
* The title is the toplevel title, which the compositor shows and matches on.

Both are set when the window is opened: `app_id` goes in `WindowOptions`, and
the title is set on the window itself.

## Depending on the crate

The library is on crates.io as `sparklemotion` and the macros as
`sparklemotion_macros`; `0.1.3` is the current release. A clone and a path
dependency works the same way, and is what the examples here use.

```toml
[dependencies]
sparklemotion = { version = "0.1.3", features = ["document"] }
gpui = { package = "gpui-pre", version = "=0.3.15" }
gpui_platform = { package = "gpui-pre-platform", version = "=0.3.15", features = ["font-kit", "wayland"] }
```

GPUI has to be the same GPUI: the library hands out GPUI types, so an app on a
different build of the GPUI family gets types that do not match. The repository
pins one exact release, `0.3.15`, and `font-kit` is not optional in practice:
without it GPUI installs a text system that draws no text and the window comes
up blank. Rust 1.100.1 or newer.

On Linux `wayland` is not optional either. `gpui-pre-platform` declares its
Linux backend with default features off, so an app that asks for `font-kit`
alone has no display library mapped into the process: it starts, says GPUI will
draw no text, and no window ever appears. `wayland` brings the backend and,
through `gpui_wgpu`, the Linux text system; `x11` is the other backend. The
library does not depend on `gpui-pre-platform` — the app declares it — so the
backend is the app's to choose, and the workspace here enables `wayland` for
the examples and the tests.

## Building the examples

The examples that lay a document out need the `document` feature, which is off
by default, and cargo skips an example whose required features are off. It
leaves the binary it built earlier in place, so a program built from an older
tree keeps running and looks like the one the current tree would build. A
stale binary is worse than a missing one, because it answers.

`scripts/build-examples.sh` builds them the way they are meant to be built:

```sh
scripts/build-examples.sh
```

It removes the example binaries first, so a missing binary means it was not
built rather than that it is out of date, and it builds from the workspace,
where the conformance crate turns the `document` feature on, with every
feature, so nothing is skipped.

A build from the workspace root does the same thing:

```sh
cargo build --release --workspace --all-features --examples
```

and a build scoped to the package does not, because nothing in that package
turns the feature on:

```sh
cargo build --release -p sparklemotion --examples
```

Every example prints the revision it was built from, so a program says which
build it is:

```
[build] sparklemotion 3cd59a9-dirty
```

The stamp is the short hash of the commit, with `-dirty` when the tree had
uncommitted changes, and `unknown` when the build did not come from a git
checkout.

## What is in the repository

| Path | What it is |
| --- | --- |
| `crates/sparklemotion` | The library: the macro, the engine adapter, the GPUI view. |
| `crates/sparklemotion_macros` | The `html!` and `html_document!` macros. |
| `crates/sparklemotion_conformance` | The reftest harness. Renders fixtures offscreen and compares them with Chrome. |
| `docs/` | The documentation, indexed at [docs/README.md](docs/README.md). |
| `site/` | The documentation site (Astro and Starlight). |

## How it is checked

Every fixture is rendered offscreen and compared with a reference picture taken
from headless Chrome. The differences are reported with pixel counts, and
[docs/conformance.md](docs/conformance.md) is written by the test run, so it
cannot drift from what the engine does. Where the engine differs from Chrome,
the difference is written down rather than described away.

Before a commit:

```bash
cargo fmt --all --check
cargo build --workspace --all-targets --all-features
cargo test --workspace --all-features
cargo clippy --workspace --all-targets --all-features --locked
cargo deny --all-features check
```

## Documentation

The site in `site/` is the public face of these documents: the quickstart, the
guides, and the pages an AI agent should read before changing anything. It is
built from the documents in `docs/`, so the support matrix on the site is the
same file the test generates.

Start at [docs/README.md](docs/README.md) for the map of the documents, and
[docs/architecture.md](docs/architecture.md) for how the engine is put together. The rules
this repository follows are in `site/src/content/docs/for-agents/working-agreement.md`.

## Licence

MIT or Apache-2.0, at your option.
