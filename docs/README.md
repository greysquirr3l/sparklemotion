# The documents

The documentation of Sparklemotion, for a reader who has the repository open. The site in
`site/` is the public face of the same material and carries the pages a reader arrives for;
these files are the whole set, including the ones the site does not publish.

Start at [architecture.md](architecture.md). It says how the engine is put together, and the
rest of the list hangs off it.

## The design

| Document | What it covers |
| --- | --- |
| [architecture.md](architecture.md) | The layers, the rules they hold, the display list, the paint backend, the window integration. |
| [html-macro.md](html-macro.md) | The `html!` and `html_document!` macros: how they lower, what they diagnose, where they stop. |
| [css-shim.md](css-shim.md) | The shim between author CSS and the engine: every rewrite it makes, every answer it gives. |
| [scroll-snap.md](scroll-snap.md) | Scroll snapping: the rules it follows, and where it differs from Chrome. |
| [performance.md](performance.md) | The frame budget, the allocation gates, and how to measure both. |

## Untrusted content and the supply chain

| Document | What it covers |
| --- | --- |
| [security.md](security.md) | The threat model for untrusted documents: what is enforced, and what a hostile document can still cost. |
| [dependency-pins.md](dependency-pins.md) | Every exact version pin, where the GPUI source comes from, and when a pin may move. |

## Running the repository

| Document | What it covers |
| --- | --- |
| [repo-operations.md](repo-operations.md) | What protects `main`, how a release gets made and published, and what the security settings are. |

## The difference from Chrome

| Document | What it covers |
| --- | --- |
| [css-support-matrix.md](css-support-matrix.md) | Which CSS the engine really applies, and which it parses and drops. |
| [conformance.md](conformance.md) | Every fixture against its reference, with the pixel counts. |
| [css-recipes.md](css-recipes.md) | The three CSS guides against Chrome, page by page. |
| [pattern-lab.md](pattern-lab.md) | The Pattern Lab's pages: what works, what does not, what is not done yet. |

## The record

| Document | What it covers |
| --- | --- |
| [spikes/dependency-coexistence.md](spikes/dependency-coexistence.md) | Spike T03: whether Blitz and GPUI live in one dependency graph, and what it costs. |
| [spikes/gpui-paint.md](spikes/gpui-paint.md) | Spike T04: what stock GPUI can paint from a custom element. |

## Two of these are written by a test

[css-support-matrix.md](css-support-matrix.md) and [conformance.md](conformance.md) are
generated, and the tests that write them compare them against the run: a file that does not
match what the engine does fails the test. After an intended change, bless them and read the
diff.

```sh
SPARKLEMOTION_BLESS=1 cargo test -p sparklemotion --features document engine::tests::matrix
SPARKLEMOTION_BLESS=1 cargo test -p sparklemotion_conformance --test conformance
```

The conformance report is the macOS report by design. Its pixel counts move with the machine's
GPU and fonts, so it is blessed on a development Mac; a run elsewhere keeps its own pass list
and gates on regressions only.
