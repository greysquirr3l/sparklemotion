# Security policy

## Reporting a vulnerability

Use GitHub private vulnerability reporting on this repository (Security tab,
"Report a vulnerability"). Don't open a public issue for a security problem.
Expect an acknowledgement within a few days.

Only the latest release and `main` get fixes while the crate is pre-1.0.

## Untrusted-content model

ohmy renders HTML and CSS documents that may come from untrusted sources. The
engine treats every document as hostile input.

- Scripts never run. There is no JavaScript engine. `<script>` content,
  inline event handler attributes, and `javascript:` URLs are inert.
- Network access is opt-in. A document can't fetch anything on its own.
  Stylesheets, images, fonts, and links load only through a resource loader the
  host application supplies, and the host decides which schemes and origins the
  loader accepts. The default loaders read embedded or explicitly allowed local
  files and nothing else.
- Local file access stays inside directories the host names. Paths from a
  document are canonicalised and rejected if they leave those directories.
- Resource use is bounded. Document size, nesting depth, and decoded image size
  have limits, so a malformed or oversized document fails with an error instead
  of exhausting memory or panicking.
- Parsing happens once at the adapter boundary into typed values. Library code
  doesn't use `unwrap`, `expect`, `panic!`, or unchecked indexing.

The `html!` macro runs at compile time on source the application author wrote.
It isn't a boundary for untrusted input.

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
