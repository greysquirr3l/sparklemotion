# Dependency pins

This file records every exact (`=`) version requirement in the resolved
dependency tree of `gpui-pre` 0.3.15, the `gpui-kit` release that pins the same
GPUI, where the GPUI source comes from, and when the pin may move.

The data comes from `Cargo.lock` and `cargo metadata --locked`. Re-derive it
after any bump with:

```sh
cargo metadata --format-version 1 --locked \
  | jq -r '.packages[] | . as $p | .dependencies[] | select(.req|startswith("=")) | "\($p.name) \($p.version) -> \(.name) \(.req)"'
```

## What Sparklemotion pins

The workspace manifest pins the GPUI family exactly:

| Workspace key | Package | Requirement |
| --- | --- | --- |
| `gpui` | `gpui-pre` | `=0.3.15` |
| `gpui_platform` | `gpui-pre-platform` | `=0.3.15` |

> **Enable `font-kit` on `gpui_platform`.** Applications that use Sparklemotion must depend on
> `gpui-pre-platform` with `features = ["font-kit"]`. Without it, on macOS
> `MacPlatform::new` logs "compiled without the `font-kit` feature, so no text will be
> rendered" and installs `NoopTextSystem`: no text is drawn anywhere, `all_font_names()` is
> empty and every font resolves to `FontId(1)`. The feature is not in
> `gpui-pre-platform`'s defaults (`default = ["multithreaded"]`) and only forwards to
> `gpui_macos/font-kit`. In the 0.3.15 manifest it is defined for macOS only; the
> `gpui-pre-platform` manifest declares no font feature for Linux or Windows (`x11` and
> `wayland` are the Linux features), so I found nothing equivalent to enable there and did
> not check how those backends load fonts.

`gpui-pre` 0.3.15 depends on `taffy` 0.15 (resolved: 0.15.1).

## The Blitz family

Sparklemotion lays documents out with Blitz, and pins it exactly:

| Workspace key | Package | Requirement |
| --- | --- | --- |
| `blitz-dom` | `blitz-dom` | `=0.3.0-beta.4` |
| `blitz-html` | `blitz-html` | `=0.3.0-beta.4` |
| `blitz-traits` | `blitz-traits` | `=0.3.0-beta.4` |

Blitz is a beta, so the pin moves with the family: `blitz-dom`, `blitz-html` and
`blitz-traits` are one release, and `stylo_taffy` is pulled in by `blitz-dom` at the same
version. Move the pin only in a change that does nothing else, and take the family
together.

### The local patch

`blitz-dom` and `stylo_taffy` are vendored in `third_party/` and patched, because the
quirks-mode rules cannot be applied outside the layout engine (see
`third_party/README.md` for what the patch is and where it is going upstream). The patch is
the only difference from the published crates, apart from one option the upstream pull
request does not carry: `DocumentConfig::quirks_fills_viewport`, which says that a document
is laid out into a box of its own rather than into the viewport, so the quirks-mode rules
have no viewport to fill.

`parley` is vendored and patched for the same reason: the rule for the width of a table cell
(the quirks standard, §3.8) is about the soft wrap opportunities around an inline box, and
those live in Parley's layout data, which Blitz cannot reach.

Two things follow from it:

- `Cargo.lock` records the three crates as path packages, so they lose their registry source
  and their checksum. The `cargo metadata` command at the top of this file still works: it
  reads the resolved tree, and the two path packages have no `=` requirement of their own.
- The published `sparklemotion` crate depends on the crates.io `blitz-dom`, because a path
  dependency is not published. The quirks-mode rules are therefore in the repository and in
  the tests, but not in the crate on crates.io, until the patch is merged upstream. The
  `quirks-mode` feature that turns them on is off by default for the same reason, so the
  published crate compiles against crates.io's Blitz. `scripts/check-publishable.sh` is the
  check that it does.

## The pins that move with another crate

Four groups in the tree are pinned to a version that another crate in the
tree uses, so a version bump on its own does not compile:

| Family | Pinned to | Follows |
| --- | --- | --- |
| `blitz-dom`, `blitz-html`, `blitz-traits`, `stylo_taffy` | `=0.3.0-beta.4` | one Blitz release |
| `style` (Stylo), `stylo_dom`, `stylo_static_prefs`, `stylo_traits` | `=0.22.0` | the Stylo release Blitz uses |
| `parley` | `=0.12.0` | the Parley release Blitz uses |
| `usvg`, `resvg` | `=0.49.0` | the release `gpui-pre` links |
| `skrifa` | `=0.44.0` | the release `gpui-pre` links through `usvg` |

The engine passes Stylo's computed values into Blitz's display list, so the
Stylo the engine holds has to be the Stylo Blitz holds. Taking Stylo 0.25
while Blitz stays on 0.3.0-beta.4 puts two copies of `stylo_dom` in the tree,
and the types stop matching:

```
error[E0308]: mismatched types
   expected `stylo_dom::ElementState`, found a different `stylo_dom::ElementState`
note: there are multiple different versions of crate `stylo_dom` in the dependency graph
```

The same happens to `usvg`: `resvg 0.49.0` re-exports the `usvg` it was
built against, so a direct `usvg 0.51.0` does not match the tree the engine
renders with. `skrifa` is pinned the same way, to `=0.44.0`, the release
`gpui-pre` links through `usvg`.

`swash` is held at 0.2.10 for the same reason. `cosmic-text` 0.19, which
`gpui-pre-wgpu` links, depends on it, and `swash` 0.2.11 asks for `skrifa`
0.50 and `read-fonts` 0.47. The tree would then carry three copies of each
instead of two, and the copy the engine holds would no longer be the copy
GPUI holds. A plain `cargo update` takes 0.2.11; hold it back with
`cargo update -p swash --precise 0.2.10` until the SVG family moves.

`blitz-dom 0.3.0-beta.7` is the release that carries `stylo ^0.25.0` and
`usvg ^0.51.0`, so these bumps land with the Blitz family bump and not
before it. The pull requests Dependabot opened for them are closed with that
reasoning: `stylo_dom` #4 and #15, `stylo_static_prefs` #1 and #13, `usvg`
#16, and — in the dependency hotfix of 2026-12-21 — `skrifa` #31, `resvg`
#33 and `usvg` #34. `.github/dependabot.yml` ignores these dependencies, so
the queue does not fill with pull requests that cannot be taken. The ignore
list comes off when the pin moves.

## gpui-kit

`gpui-kit` 0.12.0 (current as of 2026-11-30) pins `gpui-pre =0.3.15`. Sparklemotion
uses the same version so an application can depend on Sparklemotion and gpui-kit
together and share one GPUI.

## Exact pins inside gpui-pre's resolved tree

### GPUI family, all `=0.3.15`

Every `gpui-pre-*` crate pins its siblings exactly, so the whole family moves
together or not at all.

| Crate | Pins (all `=0.3.15`) |
| --- | --- |
| `gpui-pre` | `gpui-pre-bench-metrics`, `-collections`, `-http-client`, `-macros`, `-refineable`, `-scheduler`, `-shared-string`, `-sum-tree`, `-util` |
| `gpui-pre-platform` | `gpui-pre`, `-ios`, `-linux`, `-macos`, `-web`, `-wgpu`, `-windows` (target-gated) |
| `gpui-pre-macos` | `gpui-pre`, `-apple`, `-collections`, `-scheduler`, `-util` |
| `gpui-pre-apple` | `gpui-pre`, `-collections`, `-util` |
| `gpui-pre-ios` | `gpui-pre`, `-apple` |
| `gpui-pre-linux` | `gpui-pre`, `-collections`, `-http-client`, `-util`, `-wgpu` |
| `gpui-pre-windows` | `gpui-pre`, `-collections`, `-scheduler`, `-util` |
| `gpui-pre-web` | `gpui-pre`, `-http-client`, `-scheduler`, `-wgpu` |
| `gpui-pre-wgpu` | `gpui-pre`, `-collections`, `-util` |
| `gpui-pre-collections` | `gpui-pre-util` |
| `gpui-pre-refineable` | `gpui-pre-derive-refineable` |
| `gpui-pre-sum-tree` | `gpui-pre-ztracing` |
| `gpui-pre-ztracing` | `gpui-pre-zlog`, `gpui-pre-ztracing-macro` (all `=0.3.15`) |

### Third-party exact pins (normal dependencies)

Parent crate and version, then the pinned dependency. These are paired
proc-macro or implementation crates pinned by their own authors.

| Parent | Pinned dependency |
| --- | --- |
| `clap` 4.6.10 | `clap_builder =4.6.10`, `clap_derive =4.6.9` |
| `crypto-common` 0.1.7 | `generic-array =0.14.7` |
| `deranged` 0.5.9 | `deranged-macros =0.3.1` |
| `derive_more` 2.1.1 | `derive_more-impl =2.1.1` |
| `enumflags2` 0.7.12 | `enumflags2_derive =0.7.12` |
| `futures-util` 0.3.34 | `futures-macro =0.3.34` |
| `js-sys` 0.3.107 | `wasm-bindgen =0.2.130` |
| `pin-project` 1.2.0 | `pin-project-internal =1.2.0` |
| `powerfmt` 0.2.1 | `powerfmt-macros =0.1.1` |
| `ref-cast` 1.0.27 | `ref-cast-impl =1.0.27` |
| `schemars` 1.2.3 | `schemars_derive =1.2.3` |
| `serde` 1.0.230 | `serde_core =1.0.230` |
| `thiserror` 1.0.69 | `thiserror-impl =1.0.69` |
| `thiserror` 2.0.21 | `thiserror-impl =2.0.21` |
| `time` 0.3.55 | `time-core =0.1.9`, `time-macros =0.2.32` |
| `wasm-bindgen` 0.2.130 | `wasm-bindgen-macro`, `wasm-bindgen-shared` (`=0.2.130`) |
| `wasm-bindgen-futures` 0.4.80 | `js-sys =0.3.107`, `wasm-bindgen =0.2.130` |
| `wasm-bindgen-macro` 0.2.130 | `wasm-bindgen-macro-support =0.2.130` |
| `wasm-bindgen-macro-support` 0.2.130 | `wasm-bindgen-shared =0.2.130` |
| `web-sys` 0.3.107 | `js-sys =0.3.107`, `wasm-bindgen =0.2.130` |
| `zerocopy` 0.8.66 | `zerocopy-derive =0.8.66` |

`serde_core` also lists `serde_derive =1.0.230` behind `cfg(any())`, which is
never active.

The `wasm-bindgen` family only builds for wasm targets. On macOS, Linux, and
Windows these pins sit in `Cargo.lock` but are not compiled.

### Dev-only exact pins (not built for Sparklemotion)

`bumpalo` (`blink-alloc =0.4.0`, `quickcheck =1.0.3`, `rayon =1.10.0`,
`rayon-core =1.12.1`), `data-url` (`unicode-width =0.1.12`), `nom`
(`proptest =1.0.0`), `portable-atomic` (`libc =0.2.163`), `proptest`
(`trybuild =1.0.115`), `self_cell` (`once_cell =1.1.0`), `tokio`
(`tracing-mock =0.1.0-beta.1`), `time` (`time-macros =0.2.32`), and
`zerocopy` (`zerocopy-derive =0.8.66`). Dev-dependencies of dependencies are
not resolved into a downstream build.

## `serde` 1.0.230 (after the yanked 1.0.229)

On 2026-12-08 `serde`, `serde_core` and `serde_derive` 1.0.229, the versions the lockfile held,
were yanked with no yank message, and 1.0.230 was published the same day. Rather than take a
release hours old out of cooldown, the lockfile went back to 1.0.228, the newest release that is
neither yanked nor inside the cooldown, and both workspace manifests asked for `1.0.228`.

On 2026-12-21, with 1.0.230 thirteen days old and so outside the seven-day cooldown, the lockfile
moved to it and both manifests now ask for `1.0.230`. `serde_json` 1.0.157 needs `serde_core`
1.0.220 or later, so it is unaffected.

## `serde_json` 1.0.157 (security fix, taken out of cooldown)

`serde_json` is a transitive dependency of `gpui-pre` (`gpui-pre`, `gpui-pre-http-client`,
`gpui-pre-macos`, `schemars`) and a direct dependency of `sparklemotion_conformance`. The lockfile held
1.0.154.

RUSTSEC-2026-0649 ("Deserializing RawValue from Map skips JSON validation") was published
against every version before 1.0.157: code that deserializes a `serde_json::value::RawValue`
from a `Map<String, Value>` holding untrusted data could get a `RawValue` that is not one JSON
value, which lets a caller splice extra keys into JSON it builds around it. The bug needs the
`raw_value` feature, and `gpui-pre`, its HTTP client and its macOS backend all turn it on, so
whether GPUI ever deserializes a `RawValue` from a `Map` could not be ruled out from Sparklemotion's side.
Sparklemotion's own code never uses `RawValue`.

On 2026-12-08 the lockfile moved to 1.0.157, published 47 hours earlier, so the resolve needed
`CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow`. The cooldown keeps fresh releases out of a
fresh resolve in case one is malicious or broken; leaving a published advisory in a shipped
dependency for five more days was judged the larger risk, on the user's decision.

### Audit of the release

- **The bytes are what was published.** Cargo checked the downloaded `.crate` against the
  checksum in the registry index (`debc07d7…67eb9cc`), which is now the checksum in
  `Cargo.lock`.
- **The source change is the fix.** Seven files under `src/` changed (270 changed lines).
  `RawValue::from_borrowed` and `from_owned` now parse the text and reject anything but one
  JSON value with no surrounding whitespace, returning an error where they used to transmute
  unchecked; the unchecked conversions are renamed `from_already_validated_*` and kept for the
  constants and `to_owned`. The only `unsafe` lines in the diff are an existing
  `from_utf8_unchecked` moved one indent level, and the existing transmutes under their new
  names. Nothing added touches the file system, network, processes or environment.
- **The build script changed and is benign.** `build.rs` now writes two generated modules,
  `private.rs` and `private_test.rs`, into Cargo's `OUT_DIR` (a versioned `__private` module
  re-export), and otherwise only prints `cfg` lines as before. It reads only Cargo's own
  environment variables.

The bump moves a transitive dependency only and is not a `gpui-pre` bump under the policy
below.

## `zbus` 5.19.2 and 6.10.0, `zvariant` 5.15.2 (security fix, taken out of cooldown)

RUSTSEC-2026-0740 (`zbus`) and RUSTSEC-2026-0741 (`zvariant`) were published on 2026-12-29,
against the versions the section below moved to. One message from a peer that may send
messages to a program can make a service use up to 3 GiB of memory, end its connection to
the bus, or cause a panic.

On 2026-12-30 the lockfile moved to the fixed releases, all published the day before. They
are inside the seven day cooldown, so the resolve needed
`CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow`, again on the user's decision.

The fixed releases require newer companions, so five more crates moved: `zbus_macros` 5.19.2
and 6.10.0, `zbus_utils` 6.2.1, `zvariant_utils` 4.2.1 and `zruntime` 0.3.0. With the
cooldown set aside, cargo first chose the newest companions (`zbus_macros` 6.11.1,
`zbus_utils` 6.2.2, `zruntime` 0.3.1), some of them hours old. Each was put back with
`cargo update --precise` to the lowest version `zbus` 6.10.0 accepts.

### Audit of the releases

- **The bytes are what was published.** The `.crate` files hash to the checksums in
  `Cargo.lock`.
- **The source is the upstream's.** For all eight packages, `src/` and the manifest are
  byte-identical to the commit the package records, and that commit carries the release's
  tag. The project's own CI published them (crates.io trusted publishing).
- **Nothing new runs at build time.** None has a build script. The `src/` of both
  `zbus_macros` releases is unchanged. `zbus_utils` and `zvariant_utils` change one place in
  the code they generate, which now returns an error where it panicked on a missing field.
- **The new unsafe code in the fix was read.** `SharedSignature`, in `zvariant` and in
  `zbus` 6, points into a signature that an `Arc` keeps alive and that nothing mutates.
- **What was not read line by line.** The rest of the `zbus` and `zvariant` changes, and all
  of `zruntime` 0.3.0, which is a large rearrangement with new channels and locks. These were
  searched for new process, file, network and environment access, which found nothing out of
  place, and the changelogs were read. `zruntime` comes in through `notify-rust` on Linux.
- **The advisories do not reach the tree.** `cargo deny` reports none against this lockfile,
  checked with cargo-deny 0.22.3 on 2026-12-30.

## `zbus` 5.19.1 and 6.9.0 (security fix, taken out of cooldown)

`zbus` is a transitive dependency of `gpui-pre` (through `oo7`, `ashpd` and `notify-rust`
under `gpui-pre-linux`, and through `gpui-pre-macos`). The lockfile held 5.19.0 and 6.6.0.

RUSTSEC-2026-0724 ("A message with an unknown header field can cut a program off from
D-Bus") was published on 2026-12-26. A message whose header carries a field with a code the
reader does not know stops the reader, where the D-Bus specification requires such fields to
be ignored. A single message from any peer that may send messages to a program can therefore
cut the program off from the bus: a service keeps its name on the bus but answers no more
calls, and a client's pending and later calls fail. On a system bus any local user can do
this to a service, even one that runs as root.

On 2026-12-28 the lockfile moved to 5.19.1 and 6.9.0. Both releases are inside the seven day
cooldown in `.cargo/config.toml`: 5.19.1 was published eighteen hours earlier and 6.9.0 three
days earlier, so the resolve needed `CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow`. The
cooldown keeps fresh releases out of a fresh resolve in case one is malicious or broken;
leaving a published advisory in a shipped dependency was judged the larger risk, on the user's
decision.

### Audit of the releases

- **The bytes are what was published.** Cargo checked the downloaded `.crate` against the
  checksum in the registry index, which is now the checksum in `Cargo.lock`.
- **The source change is the fix.** `FieldCode` gains an `Invalid` code and an `Unknown` one,
  "that of a field that zbus ignores", in `src/message/field_code.rs`, and a header is read
  through it, so a field with a code the reader does not know is ignored, as the
  specification asks. 5.19.1 carries the same change as 6.9.0, and adds the test
  `unknown_field_and_early_fds` for it. 6.8.0, the release before 6.9.0, does not carry it:
  `src/message/field_code.rs` is the same file as 6.6.0's, so 6.9.0 is the first release of
  the six that fixes it.
- **Neither release has a build script.** Nothing in either release runs at build time.
- **The advisory does not reach the tree.** `cargo deny` reports no advisory against the
  lockfile with these two versions, checked with cargo-deny 0.22.3 against an advisory
  database fetched the same day. 5.19.1 is not in the advisory's patched range, which names
  6.9.0 and later, but it carries the same change, and it came out after the advisory was
  published.

The bump moves transitive dependencies only. It does not touch the `gpui-pre` pin, and it
is not a `gpui-pre` bump under the policy above.

## `pin-project-lite` 0.2.19 (yanked upstream, taken out of cooldown)

`pin-project-lite` is a transitive dependency of `gpui-pre` (through
`async-channel`, `tokio`, `futures-util`, `zbus` and others). It is not a
direct dependency of Sparklemotion and no workspace manifest names it.

On 2026-12-02 the upstream maintainer published 0.2.19 and, in the same hour,
yanked every published version from 0.1.0 up to and including 0.2.18. The
release notes say 0.2.19 fixes parsing bugs that made `pin-project-lite`
accept syntaxes `pin-project` rejects, one of which allows a drop-guarantee
violation. The yanked versions are not advisories: `cargo deny` reports
`error[yanked]`, and OSV and the RustSec advisory database list nothing for
them. The mass yank is the upstream's way of steering every consumer onto the
fixed release.

The lockfile therefore moved 0.2.18 to 0.2.19. Two things make this safe here:

- 0.2.19 is stricter than 0.2.18, so it can reject code 0.2.18 accepted. The
  rejection patterns are `project_replace` together with `PinnedDrop` in one
  `pin_project!` block, a handwritten `Drop` where `PinnedDrop` is disabled by
  `cfg`, `PinnedDrop` on mismatched types, and unsupported trait names in
  `#[project(!Unpin)]`. No crate in the resolved tree uses any of them:
  `tokio`, `async-lock`, `async-channel`, `event-listener` and `tracing` use
  `PinnedDrop` or `project_replace` but never both in one block, and the
  Linux-only crates (`zbus`, `oo7`, `ashpd`, `notify-rust`) do not use the
  macro at all. All twelve crates that depend on `pin-project-lite` were
  compiled against 0.2.19 to confirm this.
- 0.2.19 was published nine hours before the bump, so it was inside the seven
  day cooldown in `.cargo/config.toml` and the resolve needed
  `CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow`. The cooldown exists to keep
  fresh releases out of a fresh resolve; a yanked release is not a fresh
  release but a withdrawn one, and the only versions the cooldown would allow
  are the withdrawn ones. Taking the fix early is the lesser risk.

The bump moves a transitive dependency only. It does not touch the `gpui-pre`
pin, and it is not a gpui-pre bump under the policy above.

### Audit of the yanked release

A mass yank on crates.io is also a known way to ship a malicious version, so 0.2.19 was
audited rather than trusted. What was checked, and what it showed:

- **The bytes are what were published.** The `.crate` tarball downloaded from
  `static.crates.io` hashes to `f120c8d5…480ffe`, which is the checksum in `Cargo.lock`
  and the checksum in the registry index. The copy cargo extracted and compiled is
  byte-identical to that tarball.
- **The bytes are the upstream's.** The published `src/` is byte-identical to the
  `v0.2.19` GitHub tag, and the published `Cargo.toml.orig` matches the tag's manifest.
  The crate's own `.cargo_vcs_info.json` records commit
  `84b4841c36fc562b54b8c4be8f31d741cf20dc83`, which is the commit the `v0.2.19` tag
  points at.
- **The source is inert.** `pin-project-lite` is a `macro_rules!` crate: no build script,
  no dependencies at all (the two dependency entries are dev-only), and no filesystem,
  network, process or environment access in `src/`. Its code is expanded in the consumer
  at compile time, so the whole 1 846 lines were read. The 0.2.18 to 0.2.19 diff is
  271 lines, all of it `macro_rules!` plumbing that makes the macro *reject* more code:
  no added line does anything but tighten a compile-time check.
- **The three new `unsafe` items are the detection mechanism, and they are sound.** The
  version adds `unsafe trait GeneratedDrop<Marker> {}`, `unsafe impl GeneratedDrop<()> for
  () {}`, and a generated `unsafe impl GeneratedDrop<Marker> for $self_ty`. This is the
  usual autoref-specialization trick for asking at compile time whether a type has a
  handwritten `Drop`: `DetectDrop<T>` resolves to `PhantomData<T>` when `T: Drop` and to
  `PhantomData<()>` otherwise, so `verify_drop` only type-checks for a type whose
  `Drop` came from the macro. The trait has no methods, so its impls cannot cause
  undefined behaviour by themselves, and the unit fallback carries its safety comment.
  This is the same shape `pin-project` itself uses.
- **The mass yank is the crate's documented policy, not a new behaviour.** The changelog
  states "Releases may yanked if there is a security bug, a soundness bug, or a
  regression", and 0.2.18's own entry reads "This release has been yanked due to a bug
  fixed in 0.2.19". The same maintainer did exactly this in 2021: 0.2.5 and 0.1.12 were
  published on 2021-03-02 and every earlier version was yanked the same day, each with
  its own changelog note. The trigger here was issue #100, "Unsoundness:
  `project_replace` and `PinnedDrop` are accepted at the same time", opened by an outside
  reporter and labelled `I-unsound`.
- **The release path is sound.** The release workflow is `workflow_dispatch` only, gated on
  `github.repository_owner == 'taiki-e'`, calls a reusable workflow pinned by commit SHA
  (`taiki-e/github-actions@6808e76c…`), and publishes with crates.io OIDC trusted
  publishing rather than a long-lived token. The commit history leading to the release is
  eight focused commits by the maintainer, one per fix.
- **No account anomaly.** The crates.io owner is `taiki-e` (Taiki Endo) with
  `github_username_matches: true`, the only owner. The GitHub account dates from 2018 and
  has 271 public repositories. The repository's contributors are long-standing members of
  the Rust community, with no new contributor in the release window, and the branch list
  holds only long-lived branches.

Two gaps are worth naming rather than glossing over: 0.2.19 has **no crates.io
provenance attestation** (`/provenance` returns 404), and the release commit is
**unsigned**. Neither is new: no version of this crate has ever carried an attestation,
and the last fifteen commits are equally unsigned. So provenance cannot be checked here,
and the audit above is what stands in for it. Every other crate in the tree is covered by
`cargo deny`, which rejects yanked versions — CI would have failed on the stale lockfile
rather than let it ship.

## The macro crate, published in the same run

The library depends on the macro crate, and the release workflow uploads the
macro crate first, in the same run. The cooldown would refuse that release
while it is minutes old, so the resolve that packages the library resolves
the sibling from the local path rather than from the registry. The bytes are
the same: the local `.crate` and the published one have the same SHA-256,
`c1cd518d787c99be9ac411e887875794057a11046bb697241ea7f176d04709a6`. Nothing
else in the tree is affected, so the cooldown still holds for every
third-party crate.

## The local mirror

`gpui-pre` is published by a single maintainer, and crates.io lets an owner
*delete* a published crate outright rather than only yank it. A crate is
deletable when it was published less than 72 hours ago, or when it has a
single owner, fewer than 1000 downloads a month, and no reverse dependencies.
`gpui-pre` has roughly 1.03M downloads a month and reverse dependencies, so
deletion is blocked today; a publisher disappearing is not.

The defense is a local mirror: the `.crate` archives cargo already downloaded,
kept outside git and verified against the SHA-256 in `Cargo.lock`.

```sh
# While crates.io still serves the family:
cargo run -p sparklemotion_conformance --bin mirror_gpui -- sync

# Check the mirror against the lockfile, with no network:
cargo run -p sparklemotion_conformance --bin mirror_gpui -- verify
```

`mirror/gpui-pre/` holds one archive per family member (21 archives, 6.5 MB).
Each is checked against the checksum `Cargo.lock` records, so the mirror is
verifiable without trusting the mirror itself: a tampered archive fails the
check.

### Restoring from the mirror

Cargo's offline resolution needs the index cache blob *and* the `.crate`
archive, and the index blob cannot be reconstructed from the archive. So
restoring archives into the registry cache is not enough on its own.

What works with no registry artifacts at all is a path patch: cargo resolves
the family from disk, and the `Cargo.lock` entries for the patched packages
lose their registry source and checksum.

```sh
scripts/restore-gpui.sh

cargo --config mirror/gpui-pre-patch.toml build --offline --workspace
```

The script is a shell script rather than a Rust tool on purpose. The Rust
mirror tool lives in `sparklemotion_conformance`, which depends on `gpui-pre`, so it
cannot be built in the situation the restore path exists for. The script needs
only `tar` and a SHA-256 tool, both of which are present before any Rust build
works.

The patch changes how the family resolves, so cargo rewrites `Cargo.lock`.
Restore the committed lockfile with `git checkout Cargo.lock` once crates.io
serves `gpui-pre` again.

## Provenance

`gpui-pre` is a third-party snapshot of Zed's GPUI published to crates.io by a
single maintainer. The crate metadata states its source as `zed@a36d485`
(`zed-rev = "a36d4850f3c087bfef8a3552e2e15d72d97efdf4"`). That commit was not
found in `zed-industries/zed`, so the snapshot cannot be audited against
upstream history. Treat it as third-party code:

- Read the pinned source in `vendor/gpui-pre/` (read-only reference, not part
  of the build or the repository) when checking an API.
- Do not use Zed's `main` branch as an API reference; it differs from the
  snapshot.
- Never mix GPUI families (crates.io `gpui` 0.2.x, `gpui-fast`, or git
  dependencies on Zed) with `gpui-pre`. Mixed families duplicate GPUI and
  cause type mismatches, and crates.io refuses git dependencies.

## Bump policy

1. The `gpui-pre` pin is exact because the family pins itself exactly.
2. Move the pin only in a dedicated change that does nothing else.
3. The new version must match the `gpui-pre` version pinned by the current
   `gpui-kit` release, so applications can use Sparklemotion and gpui-kit together.
4. In that change, update both workspace keys (`gpui`, `gpui_platform`),
   refresh `Cargo.lock`, re-run the command above, update this file and the
   gpui-kit release noted here, and re-read the vendored source for API
   changes.
5. Confirm `Cargo.lock` still contains one GPUI family (`gpui-pre`) and no
   git sources, then run the full build, clippy, and test suite.

## Dependabot

`.github/dependabot.yml` groups `gpui-pre` and every `gpui-pre-*` crate into one
pull request, because the family pins itself exactly and has to move together.
Dependabot never merges it. Treat that pull request as the start of the bump
policy above: confirm the version matches the current `gpui-kit` pin and rerun
the conformance suite before merging.

The families that move with another crate are ignored in
`.github/dependabot.yml`, so Dependabot does not open a pull request that
cannot be taken. The ignore list comes off when the pin moves.
