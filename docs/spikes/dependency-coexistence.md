# Spike: Blitz and GPUI in one dependency graph (T03)

Date: 2026-12-01. Toolchain: cargo 1.100.1, rustc 1.100.1, macOS (Apple Silicon, Metal).

Question: do blitz-dom (Stylo, Parley, Taffy) and the pinned `gpui-pre =0.3.15`
compile and link into one binary, and what does it cost?

Answer: yes. See the Conclusion at the end.

## What was built

- `crates/sparklemotion/Cargo.toml`: optional `blitz-dom` and `blitz-html`, both tied to the
  `document` feature (`document = ["dep:blitz-dom", "dep:blitz-html"]`).
- `crates/sparklemotion/examples/spike_coexist.rs` (`required-features = ["document"]`):
  parses an HTML string with `blitz_html::HtmlDocument::from_html`, calls
  `resolve(0.0)` (Stylo cascade, Taffy and Parley layout), prints the layout tree to
  stdout, then opens a GPUI window in the same process.
- `crates/sparklemotion/src/adapters/secondary.rs`: a `#[cfg(feature = "document")]` attribute plus one
  `use blitz_html as _;`. Without it, `cargo::unused_dependencies = "deny"` fails
  the build (the lint only counts the library target for a normal dependency). T06
  replaces it with the real engine module.

## Versions chosen

| Crate | Version | Notes |
| --- | --- | --- |
| blitz-dom | 0.3.0-beta.4 | pinned with `=`; prerelease |
| blitz-html | 0.3.0-beta.4 | pinned with `=` |
| blitz-traits | 0.3.0-beta.4 | transitive |
| stylo | 0.22.0 | with stylo_dom, stylo_traits, stylo_atoms, selectors 0.41.0 |
| stylo_taffy | 0.3.0-beta.4 | |
| taffy | 0.15.1 | the only Taffy in the graph (also gpui-pre's) |
| parley | 0.12.0 | parley_engine 0.12.0, parley_data 0.12.0 |
| fontique | 0.12.0 | |
| skrifa | 0.44.0 | used by blitz-dom, parley_engine, usvg |
| read-fonts | 0.41.0 | used by fontique, harfrust 0.12.0, skrifa 0.44.0 |
| skrifa / read-fonts (second copy) | 0.40.0 / 0.37.0 | cosmic-text 0.19.0 via gpui-pre-wgpu; not built on macOS |

### Why beta.4 and not the latest

The registry cooldown is `global-min-publish-age = "7 days"` and it stays on. Publish
dates from crates.io, checked 2026-12-01 05:55 UTC:

| blitz-dom | Published | Age |
| --- | --- | --- |
| 0.3.0-beta.6 | 2026-11-27 02:58 | 4 days (too new) |
| 0.3.0-beta.5 | 2026-11-24 13:22 | 6 days 16 hours (too new, eligible 2026-12-01 13:22 UTC) |
| 0.3.0-beta.4 | 2026-10-16 12:59 | 46 days |

blitz has no stable 0.3 release, so cargo never selects a prerelease on its own and an
exact requirement is needed anyway. I picked beta.4, the newest release past the
cooldown, and pinned it. I did not test what cargo would resolve for a looser
requirement. cargo also notes `stylo_taffy` beta.6 as available but too new.
Revisit when beta.5 or beta.6 is old enough; the same dedicated-bump rule as the GPUI
pin applies.

## Finding 1: feature unification needed one extra feature (build failure)

First build with only the two dependencies added:

```
$ cargo build -p sparklemotion --features document
   Compiling stylo_taffy v0.3.0-beta.4
error[E0063]: missing fields `clear` and `float` in initializer of `taffy::Style<_>`
   --> stylo_taffy-0.3.0-beta.4/src/convert.rs:966:5
966 |     taffy::Style {
    |     ^^^^^^^^^^^^ missing `clear` and `float`
error: could not compile `stylo_taffy` (lib) due to 1 previous error
```

Cause: gpui-pre depends on `taffy 0.15` with the `float_layout` feature. Cargo unifies
features across the graph, so the one shared Taffy gains the `float` and `clear` style
fields, and `stylo_taffy` (built without its `floats` feature) no longer initialises
`taffy::Style` completely. Fix: enable blitz-dom's `floats` feature
(`floats = ["taffy/float_layout", "stylo_taffy/floats"]`), which is what the manifest
now does:

```toml
blitz-dom = { version = "=0.3.0-beta.4", optional = true, features = ["floats"] }
```

This is a coupling to remember: any GPUI bump that changes Taffy features can break
the blitz build again.

## Duplicate versions: `cargo tree -d`

Command: `cargo tree -d -p sparklemotion --features document`. Full output:

```text
convert_case v0.10.0
└── derive_more-impl v2.1.1 (proc-macro)
    └── derive_more v2.1.1
        ├── gpui-pre v0.3.15
        │   ├── gpui-pre-apple v0.3.15
        │   │   └── gpui-pre-macos v0.3.15
        │   │       └── gpui-pre-platform v0.3.15
        │   │           [dev-dependencies]
        │   │           └── sparklemotion v0.1.0 (/Users/ncampbell/sparklemotion/crates/sparklemotion)
        │   ├── gpui-pre-macos v0.3.15 (*)
        │   ├── gpui-pre-platform v0.3.15 (*)
        │   └── sparklemotion v0.1.0 (/Users/ncampbell/sparklemotion/crates/sparklemotion)
        │   [dev-dependencies]
        │   └── sparklemotion v0.1.0 (/Users/ncampbell/sparklemotion/crates/sparklemotion)
        ├── selectors v0.41.0
        │   ├── blitz-dom v0.3.0-beta.4
        │   │   ├── blitz-html v0.3.0-beta.4
        │   │   │   └── sparklemotion v0.1.0 (/Users/ncampbell/sparklemotion/crates/sparklemotion)
        │   │   └── sparklemotion v0.1.0 (/Users/ncampbell/sparklemotion/crates/sparklemotion)
        │   ├── stylo v0.22.0
        │   │   ├── blitz-dom v0.3.0-beta.4 (*)
        │   │   └── stylo_taffy v0.3.0-beta.4
        │   │       └── blitz-dom v0.3.0-beta.4 (*)
        │   ├── stylo_malloc_size_of v0.22.0
        │   │   ├── stylo v0.22.0 (*)
        │   │   ├── stylo_dom v0.22.0
        │   │   │   ├── blitz-dom v0.3.0-beta.4 (*)
        │   │   │   └── stylo v0.22.0 (*)
        │   │   └── stylo_traits v0.22.0
        │   │       ├── blitz-dom v0.3.0-beta.4 (*)
        │   │       └── stylo v0.22.0 (*)
        │   └── stylo_traits v0.22.0 (*)
        └── stylo v0.22.0 (*)

convert_case v0.11.0
└── proptest-macro v0.6.0 (proc-macro)
    └── proptest v1.12.0
        └── gpui-pre v0.3.15 (*)

getrandom v0.3.4
└── rand_core v0.9.5
    ├── rand v0.9.5
    │   ├── gpui-pre v0.3.15 (*)
    │   └── gpui-pre-scheduler v0.3.15
    │       ├── gpui-pre v0.3.15 (*)
    │       └── gpui-pre-macos v0.3.15 (*)
    └── rand_chacha v0.9.0
        └── rand v0.9.5 (*)

getrandom v0.4.3
├── rand v0.10.4
│   └── proptest v1.12.0 (*)
├── tempfile v3.27.0
│   ├── cbindgen v0.28.0
│   │   [build-dependencies]
│   │   └── gpui-pre-apple v0.3.15 (*)
│   ├── proptest v1.12.0 (*)
│   └── rusty-fork v0.3.1
│       └── proptest v1.12.0 (*)
└── uuid v1.29.3
    ├── accesskit v0.25.2
    │   ├── accesskit_consumer v0.39.2
    │   │   └── accesskit_macos v0.27.2
    │   │       └── gpui-pre-macos v0.3.15 (*)
    │   ├── accesskit_macos v0.27.2 (*)
    │   ├── blitz-dom v0.3.0-beta.4 (*)
    │   ├── gpui-pre v0.3.15 (*)
    │   └── gpui-pre-macos v0.3.15 (*)
    ├── gpui-pre v0.3.15 (*)
    └── gpui-pre-macos v0.3.15 (*)

hashbrown v0.17.2
└── indexmap v2.14.2
    ├── cbindgen v0.28.0 (*)
    ├── toml_edit v0.22.27
    │   └── toml v0.8.23
    │       └── cbindgen v0.28.0 (*)
    └── toml_edit v0.25.21+spec-1.1.0
        └── proc-macro-crate v3.5.0
            └── gpui-pre-macros v0.3.15 (proc-macro)
                └── gpui-pre v0.3.15 (*)

hashbrown v0.17.2
├── accesskit_consumer v0.39.2 (*)
├── accesskit_macos v0.27.2 (*)
├── fontique v0.12.0
│   ├── parley v0.12.0
│   │   └── blitz-dom v0.3.0-beta.4 (*)
│   └── parley_engine v0.12.0
│       └── parley v0.12.0 (*)
├── indexmap v2.14.2
│   ├── gpui-pre-collections v0.3.15
│   │   ├── gpui-pre v0.3.15 (*)
│   │   ├── gpui-pre-apple v0.3.15 (*)
│   │   └── gpui-pre-macos v0.3.15 (*)
│   ├── schemars v1.2.3
│   │   ├── gpui-pre v0.3.15 (*)
│   │   └── gpui-pre-shared-string v0.3.15
│   │       └── gpui-pre v0.3.15 (*)
│   ├── serde_json v1.0.154
│   │   ├── gpui-pre v0.3.15 (*)
│   │   ├── gpui-pre-http-client v0.3.15
│   │   │   └── gpui-pre v0.3.15 (*)
│   │   ├── gpui-pre-macos v0.3.15 (*)
│   │   ├── schemars v1.2.3 (*)
│   │   └── trybuild v1.0.125
│   │       [dev-dependencies]
│   │       └── sparklemotion v0.1.0 (/Users/ncampbell/sparklemotion/crates/sparklemotion)
│   └── stylo v0.22.0 (*)
├── parley v0.12.0 (*)
└── parley_engine v0.12.0 (*)

heck v0.4.1
└── cbindgen v0.28.0 (*)

heck v0.5.0
├── gpui-pre-macros v0.3.15 (proc-macro) (*)
└── strum_macros v0.28.0 (proc-macro)
    ├── strum v0.28.0
    │   ├── gpui-pre v0.3.15 (*)
    │   ├── gpui-pre-macos v0.3.15 (*)
    │   └── stylo v0.22.0 (*)
    └── stylo v0.22.0 (*)

indexmap v2.14.2 (*)

indexmap v2.14.2 (*)

log v0.4.35
├── fontdb v0.24.0
│   ├── usvg v0.48.1
│   │   └── blitz-dom v0.3.0-beta.4 (*)
│   └── usvg v0.49.0
│       ├── gpui-pre v0.3.15 (*)
│       └── resvg v0.49.0
│           └── gpui-pre v0.3.15 (*)
├── gpui-pre v0.3.15 (*)
├── gpui-pre-apple v0.3.15 (*)
├── gpui-pre-http-client v0.3.15 (*)
├── gpui-pre-macos v0.3.15 (*)
├── gpui-pre-util v0.3.15
│   ├── gpui-pre v0.3.15 (*)
│   ├── gpui-pre-apple v0.3.15 (*)
│   ├── gpui-pre-collections v0.3.15 (*)
│   └── gpui-pre-macos v0.3.15 (*)
├── html5ever v0.40.1
│   └── blitz-html v0.3.0-beta.4 (*)
├── markup5ever v0.40.0
│   ├── blitz-dom v0.3.0-beta.4 (*)
│   ├── html5ever v0.40.1 (*)
│   └── xml5ever v0.40.0
│       └── blitz-html v0.3.0-beta.4 (*)
├── resvg v0.49.0 (*)
├── selectors v0.41.0 (*)
├── simplecss v0.2.2
│   ├── usvg v0.48.1 (*)
│   └── usvg v0.49.0 (*)
├── stylo v0.22.0 (*)
├── tiny-skia v0.12.0
│   └── resvg v0.49.0 (*)
├── usvg v0.48.1 (*)
├── usvg v0.49.0 (*)
└── xml5ever v0.40.0 (*)

log v0.4.35
└── cbindgen v0.28.0 (*)
[build-dependencies]
└── stylo v0.22.0 (*)

miniz_oxide v0.8.9
├── exr v1.74.3
│   └── image v0.25.10
│       ├── blitz-dom v0.3.0-beta.4 (*)
│       ├── gpui-pre v0.3.15 (*)
│       ├── gpui-pre-apple v0.3.15 (*)
│       └── gpui-pre-macos v0.3.15 (*)
└── png v0.18.1
    ├── image v0.25.10 (*)
    └── tiny-skia v0.12.0 (*)

miniz_oxide v0.9.1
├── backtrace v0.3.77
│   ├── gpui-pre v0.3.15 (*)
│   └── gpui-pre-scheduler v0.3.15 (*)
└── flate2 v1.1.11
    ├── png v0.18.1 (*)
    ├── tiff v0.11.3
    │   └── image v0.25.10 (*)
    ├── usvg v0.48.1 (*)
    ├── usvg v0.49.0 (*)
    └── wuff v0.2.10
        └── blitz-dom v0.3.0-beta.4 (*)

objc2 v0.5.3
├── accesskit_macos v0.27.2 (*)
├── objc2-app-kit v0.2.2
│   └── accesskit_macos v0.27.2 (*)
└── objc2-foundation v0.2.2
    ├── accesskit_macos v0.27.2 (*)
    └── objc2-app-kit v0.2.2 (*)

objc2 v0.6.5
├── blitz-dom v0.3.0-beta.4 (*)
├── block2 v0.6.2
│   ├── dispatch2 v0.3.1
│   │   ├── gpui-pre-apple v0.3.15 (*)
│   │   ├── gpui-pre-macos v0.3.15 (*)
│   │   └── objc2-metal v0.3.2
│   │       ├── gpui-pre-apple v0.3.15 (*)
│   │       ├── objc2-core-video v0.3.2
│   │       │   ├── gpui-pre v0.3.15 (*)
│   │       │   ├── gpui-pre-apple v0.3.15 (*)
│   │       │   └── gpui-pre-macos v0.3.15 (*)
│   │       └── objc2-quartz-core v0.3.2
│   │           ├── gpui-pre-apple v0.3.15 (*)
│   │           └── objc2-app-kit v0.3.2
│   │               └── gpui-pre-macos v0.3.15 (*)
│   ├── gpui-pre-apple v0.3.15 (*)
│   ├── gpui-pre-macos v0.3.15 (*)
│   ├── objc2-app-kit v0.3.2 (*)
│   ├── objc2-foundation v0.3.2
│   │   ├── fontique v0.12.0 (*)
│   │   ├── gpui-pre-apple v0.3.15 (*)
│   │   ├── gpui-pre-macos v0.3.15 (*)
│   │   ├── objc2-app-kit v0.3.2 (*)
│   │   ├── objc2-metal v0.3.2 (*)
│   │   ├── objc2-quartz-core v0.3.2 (*)
│   │   ├── objc2-uniform-type-identifiers v0.3.2
│   │   │   ├── gpui-pre-macos v0.3.15 (*)
│   │   │   └── objc2-app-kit v0.3.2 (*)
│   │   └── objc2-user-notifications v0.3.2
│   │       └── gpui-pre-macos v0.3.15 (*)
│   ├── objc2-metal v0.3.2 (*)
│   └── objc2-user-notifications v0.3.2 (*)
├── dispatch2 v0.3.1 (*)
├── fontique v0.12.0 (*)
├── gpui-pre-apple v0.3.15 (*)
├── gpui-pre-macos v0.3.15 (*)
├── objc2-app-kit v0.3.2 (*)
├── objc2-core-foundation v0.3.2
│   ├── fontique v0.12.0 (*)
│   ├── gpui-pre v0.3.15 (*)
│   ├── gpui-pre-apple v0.3.15 (*)
│   ├── objc2-app-kit v0.3.2 (*)
│   ├── objc2-core-graphics v0.3.2
│   │   ├── gpui-pre-apple v0.3.15 (*)
│   │   ├── gpui-pre-macos v0.3.15 (*)
│   │   └── objc2-quartz-core v0.3.2 (*)
│   ├── objc2-core-text v0.3.2
│   │   └── fontique v0.12.0 (*)
│   ├── objc2-core-video v0.3.2 (*)
│   ├── objc2-foundation v0.3.2 (*)
│   ├── objc2-quartz-core v0.3.2 (*)
│   └── objc2-security v0.3.2
│       └── gpui-pre-apple v0.3.15 (*)
├── objc2-core-graphics v0.3.2 (*)
├── objc2-core-video v0.3.2 (*)
├── objc2-foundation v0.3.2 (*)
├── objc2-metal v0.3.2 (*)
├── objc2-quartz-core v0.3.2 (*)
├── objc2-uniform-type-identifiers v0.3.2 (*)
└── objc2-user-notifications v0.3.2 (*)

objc2-app-kit v0.2.2 (*)

objc2-app-kit v0.3.2 (*)

objc2-foundation v0.2.2 (*)

objc2-foundation v0.3.2 (*)

pollster v0.2.5
└── postage v0.5.0
    └── gpui-pre v0.3.15 (*)

pollster v0.4.0
└── gpui-pre v0.3.15 (*)

quick-error v1.2.3
└── rusty-fork v0.3.1 (*)

quick-error v2.0.1
├── image-webp v0.2.4
│   ├── image v0.25.10 (*)
│   └── resvg v0.49.0 (*)
└── tiff v0.11.3 (*)

rand v0.9.5 (*)

rand v0.10.4 (*)

rand_core v0.9.5 (*)

rand_core v0.10.1
├── chacha20 v0.10.2
│   └── proptest v1.12.0 (*)
├── getrandom v0.4.3 (*)
├── rand v0.10.4 (*)
└── rand_xorshift v0.5.0
    └── proptest v1.12.0 (*)

semver v1.0.28
└── gpui-pre-macos v0.3.15 (*)

semver v1.0.28
└── rustc_version v0.4.1
    └── embed-resource v3.0.12
        [build-dependencies]
        └── gpui-pre v0.3.15 (*)
    [build-dependencies]
    └── derive_more-impl v2.1.1 (proc-macro) (*)

serde v1.0.229
├── app_units v0.7.8
│   ├── blitz-dom v0.3.0-beta.4 (*)
│   ├── stylo v0.22.0 (*)
│   ├── stylo_malloc_size_of v0.22.0 (*)
│   └── stylo_traits v0.22.0 (*)
├── blitz-traits v0.3.0-beta.4
│   ├── blitz-dom v0.3.0-beta.4 (*)
│   └── blitz-html v0.3.0-beta.4 (*)
├── chrono v0.4.45
│   ├── gpui-pre v0.3.15 (*)
│   └── gpui-pre-scheduler v0.3.15 (*)
├── cssparser v0.38.0
│   ├── blitz-dom v0.3.0-beta.4 (*)
│   ├── selectors v0.41.0 (*)
│   ├── stylo v0.22.0 (*)
│   ├── stylo_malloc_size_of v0.22.0 (*)
│   ├── stylo_traits v0.22.0 (*)
│   └── to_shmem v0.6.0
│       ├── selectors v0.41.0 (*)
│       ├── stylo v0.22.0 (*)
│       └── stylo_traits v0.22.0 (*)
├── euclid v0.22.14
│   ├── blitz-dom v0.3.0-beta.4 (*)
│   ├── etagere v0.2.15
│   │   ├── gpui-pre v0.3.15 (*)
│   │   └── gpui-pre-apple v0.3.15 (*)
│   ├── lyon_geom v1.0.20
│   │   └── lyon_path v1.0.19
│   │       └── gpui-pre v0.3.15 (*)
│   ├── stylo v0.22.0 (*)
│   ├── stylo_malloc_size_of v0.22.0 (*)
│   └── stylo_traits v0.22.0 (*)
├── gpui-pre v0.3.15 (*)
├── gpui-pre-http-client v0.3.15 (*)
├── gpui-pre-shared-string v0.3.15 (*)
├── schemars v1.2.3 (*)
├── serde_urlencoded v0.7.1
│   └── gpui-pre-http-client v0.3.15 (*)
├── servo_arc v0.5.0
│   ├── selectors v0.41.0 (*)
│   ├── stylo v0.22.0 (*)
│   ├── stylo_malloc_size_of v0.22.0 (*)
│   ├── stylo_traits v0.22.0 (*)
│   └── to_shmem v0.6.0 (*)
├── string_cache v0.11.0
│   ├── stylo v0.22.0 (*)
│   ├── stylo_atoms v0.22.0
│   │   ├── stylo v0.22.0 (*)
│   │   ├── stylo_taffy v0.3.0-beta.4 (*)
│   │   └── stylo_traits v0.22.0 (*)
│   ├── stylo_malloc_size_of v0.22.0 (*)
│   ├── to_shmem v0.6.0 (*)
│   └── web_atoms v0.3.0
│       ├── markup5ever v0.40.0 (*)
│       └── stylo v0.22.0 (*)
├── stylo v0.22.0 (*)
├── stylo_traits v0.22.0 (*)
├── trybuild v1.0.125 (*)
└── url v2.5.9
    ├── blitz-dom v0.3.0-beta.4 (*)
    ├── blitz-traits v0.3.0-beta.4 (*)
    ├── gpui-pre v0.3.15 (*)
    ├── gpui-pre-http-client v0.3.15 (*)
    ├── stylo v0.22.0 (*)
    └── stylo_traits v0.22.0 (*)

serde v1.0.229
├── cbindgen v0.28.0 (*)
├── serde_spanned v0.6.9
│   ├── toml v0.8.23 (*)
│   └── toml_edit v0.22.27 (*)
├── toml v0.8.23 (*)
├── toml_datetime v0.6.11
│   ├── toml v0.8.23 (*)
│   └── toml_edit v0.22.27 (*)
└── toml_edit v0.22.27 (*)

serde_core v1.0.229
├── indexmap v2.14.2 (*)
├── log v0.4.35 (*)
├── semver v1.0.28 (*)
├── serde v1.0.229 (*)
├── serde_json v1.0.154 (*)
├── smol_str v0.3.7
│   ├── blitz-traits v0.3.0-beta.4 (*)
│   └── gpui-pre-shared-string v0.3.15 (*)
└── uuid v1.29.3 (*)

serde_core v1.0.229
├── serde v1.0.229 (*)
├── serde_json v1.0.154
│   └── cbindgen v0.28.0 (*)
├── serde_spanned v1.1.3
│   └── toml v1.2.3+spec-1.1.0
│       ├── embed-resource v3.0.12 (*)
│       └── trybuild v1.0.125 (*)
│       [build-dependencies]
│       └── stylo_static_prefs v0.22.0
│           ├── blitz-dom v0.3.0-beta.4 (*)
│           └── stylo v0.22.0 (*)
├── toml v1.2.3+spec-1.1.0 (*)
└── toml_datetime v1.1.3+spec-1.1.0
    ├── toml v1.2.3+spec-1.1.0 (*)
    └── toml_edit v0.25.21+spec-1.1.0 (*)

serde_json v1.0.154 (*)

serde_json v1.0.154 (*)

serde_spanned v0.6.9 (*)

serde_spanned v1.1.3 (*)

spin v0.9.9
└── flume v0.12.0
    └── gpui-pre-scheduler v0.3.15 (*)

spin v0.10.1
└── gpui-pre v0.3.15 (*)

syn v2.0.119
├── cbindgen v0.28.0 (*)
├── darling_core v0.20.11
│   ├── darling v0.20.11
│   │   ├── stylo_derive v0.22.0 (proc-macro)
│   │   │   └── stylo v0.22.0 (*)
│   │   └── to_shmem_derive v0.2.0 (proc-macro)
│   │       ├── selectors v0.41.0 (*)
│   │       ├── stylo v0.22.0 (*)
│   │       └── stylo_traits v0.22.0 (*)
│   └── darling_macro v0.20.11 (proc-macro)
│       └── darling v0.20.11 (*)
├── darling_macro v0.20.11 (proc-macro) (*)
├── derive_more-impl v2.1.1 (proc-macro) (*)
├── enumn v0.1.14 (proc-macro)
│   └── accesskit v0.25.2 (*)
├── gpui-pre-derive-refineable v0.3.15 (proc-macro)
│   └── gpui-pre-refineable v0.3.15
│       └── gpui-pre v0.3.15 (*)
├── gpui-pre-macros v0.3.15 (proc-macro) (*)
├── malloc_size_of_derive v0.1.3 (proc-macro)
│   ├── stylo v0.22.0 (*)
│   └── stylo_traits v0.22.0 (*)
├── num-derive v0.4.2 (proc-macro)
│   └── stylo v0.22.0 (*)
├── sparklemotion_macros v0.1.0 (proc-macro) (/Users/ncampbell/sparklemotion/crates/sparklemotion_macros)
│   └── sparklemotion v0.1.0 (/Users/ncampbell/sparklemotion/crates/sparklemotion)
├── phf_macros v0.14.0 (proc-macro)
│   └── phf v0.14.0
│       ├── cssparser v0.38.0 (*)
│       └── web_atoms v0.3.0 (*)
├── profiling-procmacros v1.0.18 (proc-macro)
│   └── profiling v1.0.18
│       └── gpui-pre v0.3.15 (*)
├── strum_macros v0.28.0 (proc-macro) (*)
├── stylo_derive v0.22.0 (proc-macro) (*)
├── synstructure v0.13.2
│   ├── malloc_size_of_derive v0.1.3 (proc-macro) (*)
│   ├── stylo_derive v0.22.0 (proc-macro) (*)
│   └── to_shmem_derive v0.2.0 (proc-macro) (*)
├── thiserror-impl v1.0.69 (proc-macro)
│   └── thiserror v1.0.69
│       └── postage v0.5.0 (*)
├── to_shmem_derive v0.2.0 (proc-macro) (*)
├── tracing-attributes v0.1.31 (proc-macro)
│   └── tracing v0.1.44
│       ├── gpui-pre-sum-tree v0.3.15
│       │   └── gpui-pre v0.3.15 (*)
│       └── gpui-pre-ztracing v0.3.15
│           └── gpui-pre-sum-tree v0.3.15 (*)
└── zerocopy-derive v0.8.66 (proc-macro)
    └── zerocopy v0.8.66
        ├── half v2.7.1
        │   ├── exr v1.74.3 (*)
        │   └── tiff v0.11.3 (*)
        └── ppv-lite86 v0.2.21
            └── rand_chacha v0.9.0 (*)

syn v3.0.10
├── bytemuck_derive v1.12.1 (proc-macro)
│   └── bytemuck v1.25.2
│       ├── font-types v0.12.7
│       │   └── read-fonts v0.41.0
│       │       ├── fontique v0.12.0 (*)
│       │       ├── harfrust v0.12.0
│       │       │   ├── parley_engine v0.12.0 (*)
│       │       │   ├── usvg v0.48.1 (*)
│       │       │   └── usvg v0.49.0 (*)
│       │       └── skrifa v0.44.0
│       │           ├── blitz-dom v0.3.0-beta.4 (*)
│       │           ├── parley_engine v0.12.0 (*)
│       │           ├── usvg v0.48.1 (*)
│       │           └── usvg v0.49.0 (*)
│       ├── harfrust v0.12.0 (*)
│       ├── image v0.25.10 (*)
│       ├── qoi v0.4.1
│       │   └── image v0.25.10 (*)
│       ├── read-fonts v0.41.0 (*)
│       ├── resvg v0.49.0 (*)
│       ├── rgb v0.8.53
│       │   └── resvg v0.49.0 (*)
│       ├── skrifa v0.44.0 (*)
│       ├── tiny-skia v0.12.0 (*)
│       └── tiny-skia-path v0.12.0
│           ├── gpui-pre v0.3.15 (*)
│           ├── tiny-skia v0.12.0 (*)
│           ├── usvg v0.48.1 (*)
│           └── usvg v0.49.0 (*)
├── cssparser-macros v0.7.1 (proc-macro)
│   └── cssparser v0.38.0 (*)
├── displaydoc v0.2.7 (proc-macro)
│   ├── icu_collections v2.4.0
│   │   ├── icu_casemap v2.4.0
│   │   │   └── blitz-dom v0.3.0-beta.4 (*)
│   │   ├── icu_normalizer v2.4.0
│   │   │   ├── idna_adapter v1.2.2
│   │   │   │   └── idna v1.1.0
│   │   │   │       └── url v2.5.9 (*)
│   │   │   └── parley_engine v0.12.0 (*)
│   │   ├── icu_properties v2.4.0
│   │   │   ├── blitz-dom v0.3.0-beta.4 (*)
│   │   │   ├── icu_casemap v2.4.0 (*)
│   │   │   ├── idna_adapter v1.2.2 (*)
│   │   │   ├── parley_data v0.12.0
│   │   │   │   └── parley_engine v0.12.0 (*)
│   │   │   └── parley_engine v0.12.0 (*)
│   │   ├── icu_segmenter v2.4.0
│   │   │   ├── blitz-dom v0.3.0-beta.4 (*)
│   │   │   ├── gpui-pre v0.3.15 (*)
│   │   │   ├── parley_engine v0.12.0 (*)
│   │   │   └── stylo v0.22.0 (*)
│   │   └── parley_data v0.12.0 (*)
│   ├── icu_locale_core v2.4.0
│   │   ├── blitz-dom v0.3.0-beta.4 (*)
│   │   ├── icu_casemap v2.4.0 (*)
│   │   ├── icu_locale_fallback v2.4.0
│   │   │   └── icu_segmenter v2.4.0 (*)
│   │   ├── icu_properties v2.4.0 (*)
│   │   ├── icu_provider v2.4.0
│   │   │   ├── icu_casemap v2.4.0 (*)
│   │   │   ├── icu_locale_fallback v2.4.0 (*)
│   │   │   ├── icu_normalizer v2.4.0 (*)
│   │   │   ├── icu_properties v2.4.0 (*)
│   │   │   └── icu_segmenter v2.4.0 (*)
│   │   └── parley_engine v0.12.0 (*)
│   ├── icu_properties v2.4.0 (*)
│   ├── icu_provider v2.4.0 (*)
│   ├── tinystr v0.8.5
│   │   ├── icu_locale_core v2.4.0 (*)
│   │   └── icu_locale_fallback v2.4.0 (*)
│   └── zerotrie v0.2.5
│       ├── icu_properties v2.4.0 (*)
│       ├── icu_provider v2.4.0 (*)
│       └── icu_segmenter v2.4.0 (*)
├── foreign-types-macros v0.2.4 (proc-macro)
│   └── foreign-types v0.5.0
│       ├── core-graphics v0.24.0
│       │   ├── gpui-pre-apple v0.3.15 (*)
│       │   └── gpui-pre-macos v0.3.15 (*)
│       └── gpui-pre-macos v0.3.15 (*)
├── futures-macro v0.3.34 (proc-macro)
│   └── futures-util v0.3.34
│       ├── futures v0.3.34
│       │   ├── gpui-pre v0.3.15 (*)
│       │   ├── gpui-pre-apple v0.3.15 (*)
│       │   ├── gpui-pre-http-client v0.3.15 (*)
│       │   ├── gpui-pre-macos v0.3.15 (*)
│       │   └── gpui-pre-scheduler v0.3.15 (*)
│       └── futures-executor v0.3.34
│           └── futures v0.3.34 (*)
├── pin-project-internal v1.2.0 (proc-macro)
│   └── pin-project v1.2.0
│       ├── futures-concurrency v7.7.1
│       │   └── gpui-pre v0.3.15 (*)
│       ├── gpui-pre v0.3.15 (*)
│       └── postage v0.5.0 (*)
├── proptest-macro v0.6.0 (proc-macro) (*)
├── ref-cast-impl v1.0.27 (proc-macro)
│   └── ref-cast v1.0.27
│       └── schemars v1.2.3 (*)
├── schemars_derive v1.2.3 (proc-macro)
│   └── schemars v1.2.3 (*)
├── serde_derive v1.0.229 (proc-macro)
│   ├── serde v1.0.229 (*)
│   ├── serde v1.0.229 (*)
│   ├── trybuild v1.0.125 (*)
│   └── url v2.5.9 (*)
├── serde_derive_internals v0.30.0
│   └── schemars_derive v1.2.3 (proc-macro) (*)
├── synstructure v0.14.0
│   ├── yoke-derive v0.8.4 (proc-macro)
│   │   └── yoke v0.8.4
│   │       ├── icu_collections v2.4.0 (*)
│   │       ├── icu_provider v2.4.0 (*)
│   │       ├── zerotrie v0.2.5 (*)
│   │       └── zerovec v0.11.9
│   │           ├── icu_casemap v2.4.0 (*)
│   │           ├── icu_collections v2.4.0 (*)
│   │           ├── icu_locale_core v2.4.0 (*)
│   │           ├── icu_locale_fallback v2.4.0 (*)
│   │           ├── icu_normalizer v2.4.0 (*)
│   │           ├── icu_properties v2.4.0 (*)
│   │           ├── icu_provider v2.4.0 (*)
│   │           ├── icu_segmenter v2.4.0 (*)
│   │           ├── potential_utf v0.1.6
│   │           │   ├── icu_casemap v2.4.0 (*)
│   │           │   ├── icu_collections v2.4.0 (*)
│   │           │   ├── icu_locale_fallback v2.4.0 (*)
│   │           │   └── icu_segmenter v2.4.0 (*)
│   │           └── tinystr v0.8.5 (*)
│   └── zerofrom-derive v0.1.8 (proc-macro)
│       └── zerofrom v0.1.8
│           ├── icu_collections v2.4.0 (*)
│           ├── icu_provider v2.4.0 (*)
│           ├── yoke v0.8.4 (*)
│           ├── zerotrie v0.2.5 (*)
│           └── zerovec v0.11.9 (*)
├── thiserror-impl v2.0.21 (proc-macro)
│   └── thiserror v2.0.21
│       ├── gpui-pre v0.3.15 (*)
│       └── gpui-pre-apple v0.3.15 (*)
├── yoke-derive v0.8.4 (proc-macro) (*)
├── zerofrom-derive v0.1.8 (proc-macro) (*)
└── zerovec-derive v0.11.7 (proc-macro)
    └── zerovec v0.11.9 (*)

synstructure v0.13.2 (*)

synstructure v0.14.0 (*)

thiserror v1.0.69 (*)

thiserror v2.0.21 (*)

thiserror-impl v1.0.69 (proc-macro) (*)

thiserror-impl v2.0.21 (proc-macro) (*)

toml v0.8.23 (*)

toml v1.2.3+spec-1.1.0 (*)

toml_datetime v0.6.11 (*)

toml_datetime v1.1.3+spec-1.1.0 (*)

toml_edit v0.22.27 (*)

toml_edit v0.25.21+spec-1.1.0 (*)

usvg v0.48.1 (*)

usvg v0.49.0 (*)

winnow v0.7.15
└── toml_edit v0.22.27 (*)

winnow v1.0.5
├── toml v1.2.3+spec-1.1.0 (*)
├── toml_edit v0.25.21+spec-1.1.0 (*)
└── toml_parser v1.1.7+spec-1.1.0
    ├── toml v1.2.3+spec-1.1.0 (*)
    └── toml_edit v0.25.21+spec-1.1.0 (*)
```

Reading it: the duplicates are small utility crates (convert_case, getrandom, rand,
rand_core, syn 2 and 3, thiserror 1 and 2, spin, quick-error, miniz_oxide, r-efi,
pollster, roxmltree, objc2 0.5 and 0.6, hashbrown, indexmap, serde, toml, usvg
0.48 and 0.49, and similar). The ones that matter for this project:

- **taffy is not duplicated.** blitz-dom, stylo_taffy and gpui-pre all resolve to
  `taffy 0.15.1`. The task expected two Taffy versions; that turned out not to be the
  case, and instead cost Finding 1 above.
- **usvg 0.48.1 (blitz-dom) and 0.49.0 (gpui-pre via resvg)** are two copies of the
  SVG stack, each with its own fontdb and tiny-skia path crates.
- **skrifa/read-fonts**: only 0.44/0.41 are built on macOS. The 0.40/0.37 copies come
  from cosmic-text under gpui-pre-wgpu (Linux and web backends):
  `cargo tree --workspace --all-features --target all -i skrifa@0.40.0` shows
  `skrifa 0.40.0 <- cosmic-text 0.19.0 <- gpui-pre-wgpu 0.3.15`.
- `cargo deny` reports these as `bans.multiple-versions` warnings (15 crates, all
  `warn`, none `error`). That is the level set in `deny.toml`.

No type crosses between duplicated crates. The example imports only `blitz_dom`,
`blitz_html`, `gpui` and `gpui_platform`; `grep -c taffy crates/sparklemotion/examples/spike_coexist.rs`
prints 0. The only values handed from blitz to GPUI code are a `usize` node count
and a `String`.

## `links` conflict check

Command (from `cargo metadata --format-version 1 --locked`):

```
jq -r '.packages[] | select(.links!=null) | "\(.links)\t\(.name) \(.version)"' | sort
```

Output:

```
fontconfig      yeslogic-fontconfig-sys 6.0.2
freetype        freetype-sys 0.20.1
objc_0_3        objc-sys 0.3.5
prettyplease02  prettyplease 0.2.37
rayon-core      rayon-core 1.13.0
wasm_bindgen    wasm-bindgen-shared 0.2.130
```

`cut -f1 | sort | uniq -d` over the same list is empty: every `links` key appears once.
No conflict. I did not trace which crates pull in `freetype-sys` and `yeslogic-fontconfig-sys`; each
key has exactly one owner, which is what matters here.

## `cargo deny check`

```
advisories ok, bans ok, licenses ok, sources ok       (exit 0)
```

- No new advisories, so no new `ignore` entries (the five existing dated ignores are
  unchanged).
- No licence additions: every new crate (Stylo, Servo and selectors are MPL-2.0; the
  rest MIT, Apache-2.0, Unicode-3.0, and similar) sits inside the existing allowlist.
- 15 `multiple-versions` warnings, listed in the previous section.

## Nightly check

Blitz, Stylo, Parley and Fontique build on stable 1.100.1 (the build above ran on it).
Their declared minimums are blitz-dom 1.91, stylo_taffy 1.91, parley 1.88, fontique
1.88. A search of the crate sources for crate-level `feature(...)` attributes finds only
`cfg_attr(docsrs, feature(doc_cfg))` in parley, parley_engine and fontique, and
`cfg_attr(feature = "bench", feature(test))` in selectors. Both are off in a normal
build. No crate needs nightly.

## Build time

Measured with a fresh target directory so the numbers include every dependency (a
`cargo clean -p sparklemotion` only drops the workspace crate):

```
CARGO_TARGET_DIR=/tmp/t03-dev cargo build -p sparklemotion --features document --example spike_coexist
```

| Build | Wall time |
| --- | --- |
| Clean dev build, `--features document`, example only (gpui and blitz) | 1 m 26 s (86 s) |
| Clean release build of `hello` (gpui only) | 3 m 02 s |
| Release `spike_coexist` on top of that target dir (adds blitz and relinks) | 2 m 50 s |

The registry cache was warm (sources already downloaded), so network time is excluded.
Release uses the workspace profile (`lto = "thin"`, `codegen-units = 1`). The dev
number is one run, no repeats, and other shell commands ran in the background.

## Release binary size

```
cargo build --release -p sparklemotion --example hello                                   # no blitz
cargo build --release -p sparklemotion --features document --example spike_coexist       # with blitz
```

| Binary | Bytes | MiB |
| --- | --- | --- |
| `hello` (gpui only) | 8,876,344 | 8.47 |
| `spike_coexist` (gpui + blitz) | 22,831,936 | 21.77 |
| Delta | +13,955,592 | +13.31 (+157%) |

Both binaries keep `debug = "line-tables-only"` and are not stripped, and
`spike_coexist` also carries the example's own few lines. This is an upper bound for
the engine cost, not a clean measure of the library. Blitz default features pull in
SVG (usvg), ICU case mapping, woff decoding, accesskit and
system-fonts; T06 can trim them.

## `--no-default-features` links no blitz crates

```
$ cargo tree -p sparklemotion --no-default-features -e normal -f '{lib}'
```

The output contains `gpui`, `sparklemotion_macros` and their dependencies. It contains no
`blitz_*`, `stylo*`, `parley`, `fontique`, `html5ever` or `markup5ever` entry. The only
match for `taffy` is gpui's own copy. `cargo build -p sparklemotion --no-default-features`
exits 0.

## What running the example showed

`timeout 10 cargo run -p sparklemotion --features document --example spike_coexist` printed the
layout tree (25 nodes) to stdout, then stayed running until the timeout killed it:
exit status 124. Excerpt:

```
DOCUMENT
  <html> (block) x=0 y=0 w=0 h=165
    ...
      <div .card> (flex) x=0 y=0 w=356 h=165
        <h1> (block) x=18 y=39 w=320 h=32
        <div .row> (flex) x=18 y=101 w=320 h=24
          <span> (block) x=0 y=0 w=22 h=24
          <span> (block) x=288 y=0 w=32 h=24
        <p> (block) x=18 y=133 w=320 h=14
layout tree printed: 25 nodes
```

The card is 356 wide: 320 content plus 16 padding and 2 border on each side, so the
Stylo cascade and Taffy flex layout did run. `html` and `body` report `w=0` because the
example passes no `Viewport`; T06 must set one. I did not look at the window, so the
GPUI side is only known to have started and not exited or errored within 10 seconds.
No visual verification was done.

Two blitz API traps found while writing the example, for T06:

- `Node::final_layout()` panics on text and comment nodes (`layout_data is not
  available on this node kind`). The first run of the example died on it. Check
  `Node::is_element()` first.
- `HtmlDocument::from_html` takes a `DocumentConfig`; `resolve(now)` takes the animation
  clock as an `f64`. Both fit the injected-clock rule.

## Preflight

All run from the repo root after the final change:

| Command | Exit |
| --- | --- |
| `cargo fmt --all -- --check` | 0 |
| `cargo build --workspace --all-targets --all-features` | 0 |
| `cargo test --workspace --all-features` | 0 |
| `cargo clippy --workspace --all-targets --all-features` | 0 (0 warnings) |
| `cargo deny check` | 0 |
| `cargo build -p sparklemotion --no-default-features` | 0 |
| `cargo build -p sparklemotion --example spike_coexist --features document` | 0 |

## Conclusion

**GO.** blitz-dom and blitz-html 0.3.0-beta.4 (Stylo 0.22, Parley 0.12, Taffy 0.15.1,
Fontique 0.12, skrifa 0.44) compile and link with `gpui-pre =0.3.15` into one binary on
stable Rust 1.100.1, and the example runs both engines in one process.

- No `links` conflicts, no nightly requirement, `cargo deny check` clean with no new
  ignores or licences.
- Taffy is a single shared copy (0.15.1). That removes the version-mismatch error, but it
  also means gpui-pre types and blitz types could now cross by accident, because the
  compiler will no longer object. Only the layer rule keeps them apart: blitz types
  stay under `src/adapters/secondary/engine`, gpui types under `src/adapters/primary`,
  and the display list in `src/domain` sits between them. The cost is
  feature coupling: gpui-pre turns on Taffy's `float_layout`, so blitz-dom needs its
  `floats` feature. A GPUI or blitz bump can break this; the bump policy should rerun
  this spike's build.
- Costs: about +13.3 MiB on a release binary (upper bound, defaults on, unstripped) and
  roughly 86 s extra on a clean dev build. Both are confined to the `document` feature.
- Risks left for later tasks: blitz is a prerelease (0.3.0-beta), so its API may move
  between betas and each bump needs its own change; beta.5 and beta.6 are not yet past
  the 7-day cooldown; the window was not inspected visually; usvg is duplicated.

The out-of-process fallback is not needed.

Note for T06: its verify check
`grep -rlE "blitz_(dom|html|traits)" crates/sparklemotion/src | grep -v adapters/secondary/engine`
would match this spike's `#[cfg(feature = "document")] use blitz_html as _;` in
`crates/sparklemotion/src/adapters/secondary.rs`. T06 must remove that line.
