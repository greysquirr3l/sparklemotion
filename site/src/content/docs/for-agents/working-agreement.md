---
title: The working agreement
description: The rules an agent follows when it changes Sparklemotion itself.
---

These are the rules the repository follows. They exist because each one was learned the
expensive way, and breaking one of them costs a day.

## The engine is fixed, never the author's CSS

When a page in a fixture renders differently from Chrome, the engine is wrong, not the
page. The Chrome references in `crates/sparklemotion_conformance/fixtures/` are authoritative, and
the guides' CSS is copied into the fixtures character for character so that nobody can
quietly bend a stylesheet to fit the engine.

## Never widen a tolerance to hide a difference

A fixture declares how far its rendering may stray, in the two numbers WPT uses
(`maxDifference` and `totalPixels`). Widening one to make a failing page pass is not a
fix, it is a way of losing the signal. Fix the engine instead.

There is one exception in the tree, and it is written down where it is used: the floating
label guide's controls page, where what is left of the difference is the antialiasing of
the controls' edges, the same class the split button's fixture already tolerates at 200.

## The layers hold

`domain` and `application` hold no GPUI, no Blitz, no Stylo, no Parley and no Taffy.
They are pure value types and use cases. The engine lives under
`adapters/secondary`, the GPUI side under `adapters/primary`. The evaluator checks this
rule, so a shortcut through it is a failed evaluation, not a style note.

## The documentation stays honest

A fixture that fails is reported as a failure, with its pixel counts, in
`docs/conformance.md`. The report is the machine's own run, so it is regenerated on the
machine that runs it, and a report that does not match the run fails the test.

## The fonts the tests load are pinned

The repository ships the font it tests against: the pattern lab's Inter is tracked at
`crates/sparklemotion/examples/assets/`, with its SIL OFL licence beside it, so a fresh clone
runs the tests with no setup step.

The WPT fonts the conformance fixtures load are not the repository's, and they stay out of
git. `fetch_wpt_fonts` restores them from the pinned web-platform-tests commit and checks
every one against `fixtures/wpt/FONT-CHECKSUMS`, so the bytes the fixtures load are the
bytes the repository records. A font that does not match fails the run.

## Expect, do not allow

A lint that is expected to fire is written `#[expect(lint, reason = "...")]`, with the
reason. `#[allow]` hides the next one as well. `unwrap`, `expect`, `panic` and
indexing are refused outside tests.

## The preflight before every commit

```bash
cargo fmt --all --check
cargo build --workspace --all-targets --all-features
cargo test --workspace --all-features
cargo l --locked
cargo deny --all-features check
```

A commit that skipped it is a commit that will fail on the machine that runs CI.

## Commits

A lowercase conventional subject, a prose body that says why the change is the right
one, and no scratch files left behind.
