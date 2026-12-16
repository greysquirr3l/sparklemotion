---
title: The preflight and the traps
description: The commands to run, and the things that will waste an afternoon.
---

## The commands

```bash
cargo fmt --all --check
cargo build --workspace --all-targets --all-features
cargo test --workspace --all-features
cargo l --locked          # clippy, the same command CI runs
cargo deny --all-features check
```

Clippy is strict: pedantic, nursery and all at warn, and warnings are errors. The exit
code matters. A clippy run piped into `grep` reports success when it failed, which has
happened here more than once.

## The goldens

The engine's display lists are compared with checked-in JSON, one per fixture page, in
`crates/sparklemotion/tests/golden/`. When a change is meant to alter a list:

```bash
SPARKLEMOTION_BLESS=1 cargo test -p sparklemotion --features document,serde display_list::tests::golden
```

Read the diff before committing it. `SPARKLEMOTION_BLESS` rewrites only when it is exactly `1`.

## The conformance report

`docs/conformance.md` and `crates/sparklemotion_conformance/expected-passes.txt` are the macOS
machine's own run. On that machine:

```bash
SPARKLEMOTION_BLESS=1 cargo test -p sparklemotion_conformance --test conformance
```

The bless rewrites both files; read the diff and commit them from the machine that has the
GitHub credentials, not from the one that took the measurements.

## The Chrome references

Each fixture's Chrome picture was taken on macOS, because that is where the reference
screenshots live. On Linux the same fixture compares against `<name>.linux.png`, which
exists for the other areas but not for the recipes, so the guide pages report "no Chrome
reference" there.

Headless Chrome paints a band over the bottom of every screenshot, and the band's height
moves from run to run. The harness paints over it, and the rows it covers are left out of
the comparison. A reference that Chrome draws two different ways is not written at all: the
tool names the page and fails.

## The fonts

The WPT fonts are not in git. If a test fails with a missing font, fetch them:

```bash
cargo run -p sparklemotion_conformance --bin fetch_wpt_fonts
```

That command also checks what it finds against `fixtures/wpt/FONT-CHECKSUMS`, so a font
that does not match fails the run rather than being used.

The repository's own font is the pattern lab's Inter, and it is tracked, with its SIL OFL
licence beside it, at `crates/sparklemotion/examples/assets/`. A fresh clone needs no
setup step for it; if it is missing, the checkout is incomplete.

## The macOS machine

The pixel tests and the conformance report need macOS, on a machine that is reached over
the network by name (`saudade.local`). It sleeps when it is idle, and the SSH settings
have to be told not to reuse a dead control socket:

```bash
ssh -o ControlMaster=no -o ControlPath=none saudade.local
```

Files generated on that machine are committed from the machine with the credentials, not
from that one.
