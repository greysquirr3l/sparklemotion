# Security policy

## Reporting a vulnerability

Use GitHub private vulnerability reporting on this repository (Security tab,
"Report a vulnerability"). Don't open a public issue for a security problem.
Expect an acknowledgement within a few days.

Only the latest release and `main` get fixes while the crate is pre-1.0.

## Untrusted-content model

ohmy is meant to render HTML and CSS documents that may come from untrusted
sources, and to treat every document as hostile input. The document loaders do
not exist yet, so most of that model is still a plan. This section keeps the two
apart.

### Enforced now

- No script engine. No crate in the workspace depends on a JavaScript engine,
  so nothing can run script. This holds because nothing parses documents yet,
  not because of a sandbox.
- The manifest denies these lints for all three crates (each crate sets
  `[lints] workspace = true`): rustc `warnings`, and clippy `unwrap_used`,
  `expect_used`, `panic`, `indexing_slicing`, `cast_ptr_alignment` and the
  `suspicious` group. CI runs `cargo l --locked`, which is clippy over all
  targets and features. The denies cover tests and examples as well as library
  code. They are lint checks, not proof that no code path can fail.
- The `html!` macro runs at compile time on source the application author
  wrote. It isn't a boundary for untrusted input.
- Supply-chain checks run in CI. See below.

### Planned (T07, not yet implemented)

None of the following exists in the repository today.

- Network access off by default. A document can't fetch anything on its own.
  Stylesheets, images, fonts, and links load only through a resource loader the
  host supplies, and the host decides which schemes and origins it accepts.
- Loader allowlist. The default loaders read embedded or explicitly allowed
  local files and nothing else.
- Path canonicalisation. Local paths from a document are canonicalised and
  rejected if they leave the directories the host names.
- Resource limits on document size, nesting depth, and decoded image size. The
  default values will be set and documented in T07.
- Graceful degradation. A malformed or oversized document fails with an error
  instead of exhausting memory or panicking.
- Inert scripting content. `<script>` content, inline event handler attributes,
  and `javascript:` URLs will be ignored when the document parser lands.
- Parsing once at the adapter boundary into typed values.

## Supply chain

- `Cargo.lock` is committed and CI builds with `--locked`.
- `cargo deny` checks advisories, licenses, and sources on every change. Advisory
  ignores in `deny.toml` carry a reason and a date.
- Cargo's `registry.global-min-publish-age` holds fresh resolves to releases at
  least seven days old.
- GitHub Actions run with `contents: read` unless a job needs more, third-party
  actions are pinned by commit SHA, and no workflow uses `pull_request_target`
  or `workflow_run` chains.
- Dependabot groups the `gpui-pre` family into one pull request. Nobody
  auto-merges it. See `docs/dependency-pins.md` for the bump policy.
