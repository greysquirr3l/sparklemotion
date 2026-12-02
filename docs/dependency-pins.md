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

## What ohmy pins

The workspace manifest pins the GPUI family exactly:

| Workspace key   | Package             | Requirement |
| --------------- | ------------------- | ----------- |
| `gpui`          | `gpui-pre`          | `=0.3.15`   |
| `gpui_platform` | `gpui-pre-platform` | `=0.3.15`   |

> **Enable `font-kit` on `gpui_platform`.** Applications that use ohmy must depend on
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

## gpui-kit

`gpui-kit` 0.12.0 (current as of 2026-11-30) pins `gpui-pre =0.3.15`. ohmy
uses the same version so an application can depend on ohmy and gpui-kit
together and share one GPUI.

## Exact pins inside gpui-pre's resolved tree

### GPUI family, all `=0.3.15`

Every `gpui-pre-*` crate pins its siblings exactly, so the whole family moves
together or not at all.

| Crate                  | Pins (all `=0.3.15`)                                                                                                                     |
| ---------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| `gpui-pre`             | `gpui-pre-bench-metrics`, `-collections`, `-http-client`, `-macros`, `-refineable`, `-scheduler`, `-shared-string`, `-sum-tree`, `-util` |
| `gpui-pre-platform`    | `gpui-pre`, `-ios`, `-linux`, `-macos`, `-web`, `-wgpu`, `-windows` (target-gated)                                                       |
| `gpui-pre-macos`       | `gpui-pre`, `-apple`, `-collections`, `-scheduler`, `-util`                                                                              |
| `gpui-pre-apple`       | `gpui-pre`, `-collections`, `-util`                                                                                                      |
| `gpui-pre-ios`         | `gpui-pre`, `-apple`                                                                                                                     |
| `gpui-pre-linux`       | `gpui-pre`, `-collections`, `-http-client`, `-util`, `-wgpu`                                                                             |
| `gpui-pre-windows`     | `gpui-pre`, `-collections`, `-scheduler`, `-util`                                                                                        |
| `gpui-pre-web`         | `gpui-pre`, `-http-client`, `-scheduler`, `-wgpu`                                                                                        |
| `gpui-pre-wgpu`        | `gpui-pre`, `-collections`, `-util`                                                                                                      |
| `gpui-pre-collections` | `gpui-pre-util`                                                                                                                          |
| `gpui-pre-refineable`  | `gpui-pre-derive-refineable`                                                                                                             |
| `gpui-pre-sum-tree`    | `gpui-pre-ztracing`                                                                                                                      |
| `gpui-pre-ztracing`    | `gpui-pre-zlog`, `gpui-pre-ztracing-macro` (all `=0.3.15`)                                                                               |

### Third-party exact pins (normal dependencies)

Parent crate and version, then the pinned dependency. These are paired
proc-macro or implementation crates pinned by their own authors.

| Parent                               | Pinned dependency                                        |
| ------------------------------------ | -------------------------------------------------------- |
| `clap` 4.6.10                        | `clap_builder =4.6.10`, `clap_derive =4.6.9`             |
| `crypto-common` 0.1.7                | `generic-array =0.14.7`                                  |
| `deranged` 0.5.9                     | `deranged-macros =0.3.1`                                 |
| `derive_more` 2.1.1                  | `derive_more-impl =2.1.1`                                |
| `enumflags2` 0.7.12                  | `enumflags2_derive =0.7.12`                              |
| `futures-util` 0.3.34                | `futures-macro =0.3.34`                                  |
| `js-sys` 0.3.107                     | `wasm-bindgen =0.2.130`                                  |
| `pin-project` 1.2.0                  | `pin-project-internal =1.2.0`                            |
| `powerfmt` 0.2.1                     | `powerfmt-macros =0.1.1`                                 |
| `ref-cast` 1.0.27                    | `ref-cast-impl =1.0.27`                                  |
| `schemars` 1.2.3                     | `schemars_derive =1.2.3`                                 |
| `serde` 1.0.229                      | `serde_core =1.0.229`                                    |
| `thiserror` 1.0.69                   | `thiserror-impl =1.0.69`                                 |
| `thiserror` 2.0.21                   | `thiserror-impl =2.0.21`                                 |
| `time` 0.3.55                        | `time-core =0.1.9`, `time-macros =0.2.32`                |
| `wasm-bindgen` 0.2.130               | `wasm-bindgen-macro`, `wasm-bindgen-shared` (`=0.2.130`) |
| `wasm-bindgen-futures` 0.4.80        | `js-sys =0.3.107`, `wasm-bindgen =0.2.130`               |
| `wasm-bindgen-macro` 0.2.130         | `wasm-bindgen-macro-support =0.2.130`                    |
| `wasm-bindgen-macro-support` 0.2.130 | `wasm-bindgen-shared =0.2.130`                           |
| `web-sys` 0.3.107                    | `js-sys =0.3.107`, `wasm-bindgen =0.2.130`               |
| `zerocopy` 0.8.66                    | `zerocopy-derive =0.8.66`                                |

`serde_core` also lists `serde_derive =1.0.229` behind `cfg(any())`, which is
never active.

The `wasm-bindgen` family only builds for wasm targets. On macOS, Linux, and
Windows these pins sit in `Cargo.lock` but are not compiled.

### Dev-only exact pins (not built for ohmy)

`bumpalo` (`blink-alloc =0.4.0`, `quickcheck =1.0.3`, `rayon =1.10.0`,
`rayon-core =1.12.1`), `data-url` (`unicode-width =0.1.12`), `nom`
(`proptest =1.0.0`), `portable-atomic` (`libc =0.2.163`), `proptest`
(`trybuild =1.0.115`), `self_cell` (`once_cell =1.1.0`), `tokio`
(`tracing-mock =0.1.0-beta.1`), `time` (`time-macros =0.2.32`), and
`zerocopy` (`zerocopy-derive =0.8.66`). Dev-dependencies of dependencies are
not resolved into a downstream build.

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
   `gpui-kit` release, so applications can use ohmy and gpui-kit together.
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
