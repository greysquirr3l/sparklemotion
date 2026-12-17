# Repository operations

How to maintain this repository: what protects `main`, how a release gets made
and published, and what the security settings are.

None of this belongs in the [README](../../README.md), which is for people
_consuming_ the crates. It lives here because it is about running the
repository, not using the library.

Contents:

- [Branch protection](#branch-protection)
  - [The nine status checks](#the-nine-status-checks)
  - [The `enforce_admins` deviation](#the-enforce_admins-deviation)
  - [The two-account review pattern](#the-two-account-review-pattern)
- [Security settings](#security-settings)
- [Releasing](#releasing)
  - [What each run state means](#what-each-run-state-means)
  - [The order the crates go up in](#the-order-the-crates-go-up-in)
  - [The first release](#the-first-release)
  - [The secret the release needs](#the-secret-the-release-needs)
- [When CI is red for no code reason](#when-ci-is-red-for-no-code-reason)

## Branch protection

`main` is protected by [`.github/branch-protection.json`](../../.github/branch-protection.json),
which follows the OpenSSF Baseline branch-protection controls. Re-apply it with:

```bash
./scripts/apply-branch-protection.sh          # defaults to the current repo
./scripts/apply-branch-protection.sh owner/repo
```

There is no sync _from_ GitHub. Editing protection in the settings UI works,
but the next run of that script reverts it, so changes belong in the file.

| Setting | Value | Why |
| --- | --- | --- |
| Required PR reviews | 1 | No direct commits to `main` without review |
| Stale reviews dismissed | yes | Approval does not survive new pushes |
| Conversation resolution | required | Review threads get resolved, not ignored |
| Force pushes | blocked | |
| Branch deletion | blocked | Deleting the primary branch is deliberate |
| Status checks | 9, strict | See below |
| **`enforce_admins`** | **`false`** | **Deviation — see below** |

**Applying this needs the `admin` permission, not just `push`.** A
collaborator with push access gets a 404 from `apply-branch-protection.sh`
rather than a 403, because the API refuses to reveal branch protection to a
non-admin. The script prints what to check when that happens.

### The nine status checks

They are the names CI actually _reports_, not the job ids in `ci.yml`.

```
fmt   clippy   deny   bench   alloc   check-linux   check-windows
test
analyze
```

`analyze` comes from `codeql.yml`, not from `ci.yml`. It is listed here
because branch protection does not care which workflow reports a context —
only the name.

**`analyze` was skipped until the repository became public.** CodeQL needs a
paid add-on for a private repository, so the job carried a
`if: github.event.repository.private == false` guard and reported *skipped*
rather than *passed*. A required context that never reports blocks every
merge, so it was left out of the list until the repository was public and the
guard started reporting for real. If the repository is ever made private
again, remove `analyze` from the payload in the same commit, or `main` becomes
unmergeable on a context that will never report.

Renaming a CI job means updating this file in the same commit, or `main`
becomes unmergeable on a context that will never report.

### The `enforce_admins` deviation

`enforce_admins` is `false`. An admin can push straight to `main`, without a
pull request, without a review, and without waiting for the checks.

That is a deliberate choice, and it is the one place where this repository
does not follow the OpenSSF Baseline controls. The baseline treats an
unreviewed admin push as a finding, because an admin is exactly the account
that a compromised session would use.

The cost is real and worth stating plainly: **the required status checks do
not gate an admin.** On a green `main`, an admin push can ship a change that
no CI run ever saw. The checks still mean something for every pull request
and for every non-admin push; they are not a guarantee that what is on
`main` passed them.

Turn it on with one edit — `"enforce_admins": true` in the payload, then
re-run the script — and the deviation disappears. Until then, the `release`
environment gate is the only thing standing between a green run and a
published crate.

### The two-account review pattern

`main` requires one approving review. A pull request cannot be approved by
its own author, so a single account cannot merge its own work — which is
why this repository has two: `greysquirr3l` (admin) and `sosh-ncampbell`
(write). The pattern is that each approves the other's pull requests.

Switch accounts with `gh auth switch --user <login>`, and switch back
afterwards — the active account is what determines the pull request's author
and who can approve it.

The same two accounts are the required reviewers on the `release`
environment, with `prevent_self_review` on. A release triggered by one
account has to be approved by the other. See
[Releasing](#releasing).

## Security settings

These live in GitHub's database, not in the tree. There is no apply script for
them the way there is for branch protection, so nothing reverts them — but
nothing records them either, which means the next person inherits settings
they did not set and cannot account for. This section is that record.

| Setting | State | What it does |
| ------- | ----- | ------------ |
| Dependabot vulnerability alerts | on | Raises an alert when a published advisory hits a dependency already in the tree |
| Dependabot security updates | on | Opens the fix pull request itself |
| Secret scanning | on | Scans the history for credentials |
| Push protection | on | **Blocks a push** containing a recognised secret |

All four were turned on when the repository became public. They are free on
a public repository; on a private one, secret scanning and push protection
need a paid plan.

Turn one on or off with `PATCH /repos/{owner}/{repo}`:

```bash
gh api --method PATCH repos/greysquirr3l/sparklemotion \
  -f 'security_and_analysis[secret_scanning_push_protection][status]=enabled' \
  --jq .security_and_analysis.secret_scanning_push_protection.status
```

Still off by choice: `secret_scanning_validity_checks` (only matters for
fine-grained PATs and SSH keys) and
`secret_scanning_non_provider_patterns` (deprecated; it stays disabled on its
own and is not worth forcing).

### The site's dependency advisories

Three moderate advisories in §css-what§ surfaced when the repository became
public: GHSA-4x64-245j-54h4, GHSA-2xp8-p559-r942 and GHSA-9j36-46c5-8qff.
All three are fixed in §css-what§ 8.1.0.

Nothing in the tree asks for 8, and there is no upstream release that moves
anything to ask for it. §svgo§ 4.1.0 is the latest and pins
§css-what ^7.0.0§, and the §css-select§ it uses pins it too. §css-select§
7.0.0 does want §css-what ^8.0.0§, but §svgo§ 4.1.0 does not accept
§css-select§ 7. The override in §site/pnpm-workspace.yaml§ is the only route
to the patched version:

§§§yaml
overrides:
  'css-what': 8.1.0
§§§

The exposure is a build-time one. §css-what§ reaches the tree through
§svgo§, which arrives with §astro§ and §shiki§; it is a build-time tool
that optimises SVG assets and stylesheets while the site is built, and never
something a visitor's browser runs. The selectors it parses are the ones in
this repository's own assets — the three SVGs in §site/public/§ are copied
verbatim and never reach it — so the scope-escape advisory has no untrusted
input to act on. The two call-stack advisories would turn a deeply nested
selector into a failed build, which is a nuisance rather than a compromise.

Dependabot's own report agrees with the analysis above: it records the
update as §security_update_not_possible§, with 7.0.0 the latest version the
declared ranges allow and 8.1.0 the earliest fixed one. The override is
therefore not a workaround for a broken report — it is the only route the
report itself says does not exist. With it in place, Dependabot re-scans the
default branch and records all three alerts as **fixed**.

Re-check when §svgo§ moves. A release that accepts §css-select§ 7 makes the
override unnecessary, and the override should go in the same commit that
removes the need for it.

These advisories were also reported against a lockfile Dependabot was not
watching, so nothing opened a pull request for them. The §npm_and_yarn§
entry for §/site§ in §.github/dependabot.yml§ is what fixes that: a
lockfile that is never updated by hand is a lockfile that silently keeps a
known-vulnerable transitive version.

### The dependency scan is in CI, not here

`cargo deny` runs in CI as the `deny` job and reads the committed
`Cargo.lock`. These settings read manifests, and neither of them sees a
lockfile. The two are complementary, not alternatives: the settings catch a
new advisory against a dependency you already have, and the CI job catches a
dependency you already have against a new advisory.

## Releasing

The chain is:

```
CI (on main, green) → auto-tag.yml → tag → release.yml → crates.io
```

### What each run state means

Most green pushes to `main` are **not** releases, so the states below come up
often. None of the first three is a failure.

| What you see | What it means | What to do |
| --- | --- | --- |
| Auto Tag: `tag v0.1.1 already exists; nothing to do` | The workspace version is `0.1.1` and `v0.1.1` is already tagged on an earlier commit. Correct — this push is not a release. | Nothing. To release, bump the version. |
| Release: `No tag points at <sha>; nothing to release` | The consequence of the above, one workflow later. Correct, and the run is green. | Nothing. |
| Release: `Resolved release tag: v0.1.1` | A tag was found and the release is starting. | Wait, then approve the gate. |
| Release: `publish` sitting in **waiting** | Packaging verification is done. This is the approval gate, and it is the only place a human is required. | **Approve and deploy** on the run page. |
| crates.io shows the version, but no GitHub Release yet | The release page is created after the upload, by a later job. | Nothing. |

**The only trigger is a version bump.** Auto Tag creates `v<workspace
version>` only when that tag does not already exist, so re-tagging cannot
produce a release, and re-running `release.yml` cannot either — a tag
already on an earlier commit means the version has to change.

```bash
# the one edit that starts a release
grep -n '^version' Cargo.toml
```

Then: bump → open a pull request → merge → CI green → Auto Tag tags →
Release runs → approve once.

### The order the crates go up in

Two crates are published, and the order is not a preference:

```
sparklemotion_macros     (the macro crate — the leaf)
sparklemotion            (the library — depends on the macro crate)
```

`sparklemotion_conformance` is not published; it carries `publish = false`.

The library declares the macro crate as `path` + `version`. Publishing strips
the `path`, and the stripped manifest is re-resolved against the registry
*before* anything can be built or uploaded — so the macro crate has to be on
crates.io before the library can be packaged at all. The publish job waits for
each version to become resolvable on the registry before starting the next
upload, because a crate uploaded a second ago is not necessarily in the
registry index yet.

The first release took two runs, and the idempotency is what carried it. The
macro crate went up in the run that failed on the library, and the library went
up in a re-dispatch, which skipped the crate that was already on crates.io.
Both crates record the commit the tag names.

### The first release

The first release is the one where the two crates are published for the first
time, and it has a constraint that every later release does not.

`cargo publish --dry-run -p sparklemotion` **cannot** pass until
`sparklemotion_macros` is on crates.io:

```
error: failed to prepare local package for uploading

Caused by:
  no matching package named `sparklemotion_macros` found
  location searched: crates.io index
```

`--no-verify` does not help. The resolution it skips is the build, not the
packaging. There is no flag that packages a crate whose declared dependency
is not on the registry, because that is the exact state the registry is being
asked to accept.

So the `verify` job checks the two crates differently, and says which path it
took:

- **`sparklemotion_macros`** — the leaf, with no internal dependency. A full
  `cargo publish --dry-run`: package, manifest lint, and a build of the
  packaged source against registry-resolved third-party dependencies.
- **`sparklemotion`** — `cargo package --list` (the manifest parses and the
  files that would ship are the files expected) and
  `cargo check --all-features --locked` (it builds, with the sibling resolved
  from the workspace rather than from crates.io). Its packaging is verified by
  the upload itself.

From the second release onward, the macro crate is on the registry, the
dry-run passes, and both crates are verified in full.

### The publishable crate

The library is published with its `document` feature, and that feature needs a Blitz
with the quirks-mode patch. The published crate resolves Blitz from crates.io, where the
patch is not, so the rules live behind the `quirks-mode` feature, which is off by
default.

No build inside the workspace can catch that, because the workspace patches Blitz and
so builds against the patched copy. `scripts/check-publishable.sh` builds the crate
from outside the workspace, where the patch does not apply, and CI runs it as the
`publishable` job. The release workflow runs the same script before anything is
uploaded, so a crate that only compiles against the patched copy never reaches
crates.io.

### The sibling and the cooldown

The library depends on the macro crate, and the publish job uploads the macro
crate first, in the same run. The repository's seven-day dependency cooldown
(`.cargo/config.toml`) refuses a release that young, so the resolve that
packages the library would fail on the crate the same run has just uploaded:

```
version 0.1.1 is too new (published 2 seconds ago, minimum age 7 days)
```

The sibling is resolved from the local path instead. It is the same source at
the same commit, and the bytes cargo packages from it are byte-for-byte the
bytes the registry serves: the local `.crate` and the published one have the
same SHA-256, `c1cd518d…04709a6`. Only that one package bypasses the age
filter, so every third-party crate in the tree still resolves to the version
the lockfile pins.

The other way out is to turn the age filter off for the whole resolve, with
`CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow`. That would also let
third-party releases published in the last seven days into the verification
build, which is what the cooldown is for. The repository has taken that
exception twice before, for a yanked crate and for a security fix; both are
recorded in `docs/dependency-pins.md`.

The publish job also checks out the tag it is publishing, so the commit the
crate records in `.cargo_vcs_info.json` is the tagged one. A manual dispatch
names a tag but runs from another ref, so without that the artifact would
come from the branch.

### The secret the release needs

The publish job reads `CARGO_REGISTRY_TOKEN` from the repository secrets. A
scoped crates.io token is enough — it needs publish rights on the two crates
and nothing else. Without the secret the job warns and skips rather than
failing the chain, so the `verify` result above is still reported.

### The approval gate

The upload sits behind the `release` GitHub environment, which carries
required reviewers. **An environment with no protection rules is a label, not
a gate**, and this environment's rules are load-bearing: if they are ever
cleared, this workflow uploads to crates.io on a green run and a timer, which
is the failure the gate is there to prevent. Check them before trusting a
green run:

```bash
gh api repos/greysquirr3l/sparklemotion/environments/release \
  --jq '.protection_rules'
```

The rules that should be there: `required_reviewers` with both accounts,
`prevent_self_review: true`, `can_admins_bypass: false`.

Approve it from the run's page — **Approve and deploy**. Do not expect `gh`
to do it. A default `gh auth login` yields an OAuth App token (`gho_`), and
the deployment-review routes answer `404 Not Found` with one, on both
accounts, including as a repository admin. That is not a permissions problem
and no scope fixes it; the UI path is one click and it works.

A tag is created with `GITHUB_TOKEN`, which deliberately does **not** trigger
other workflows' `on: push` filters — which is why `release.yml` listens for
`workflow_run` rather than `push: tags`. A manual `workflow_dispatch` naming
a tag re-runs a release the trigger missed.

### What the release does not do

There is no binary to ship. Both published crates are libraries, so there are
no release artifacts to build for three platforms and no archive to attach —
the crates.io entry is the artifact. There is also no Scorecard workflow in
`.github/workflows/`, so the branch-protection posture above is a claim in
this document rather than something the service measures. That is deliberate:
the checks that would be measured are the ones already enforced by the
branch protection itself.

## When CI is red for no code reason

Check the annotation before reading any logs:

> The job was not started because recent account payments have failed or
> your spending limit needs to be increased

That is an Actions **billing** refusal. Every job dies, the run reports
failure, and nothing was ever compiled — so it reads as a wall of breakage
when it is one billing page.

This repository was private when it was first pushed, and the paid-plan
minutes had run out: every job failed with an empty step list, within
seconds of starting. A public repository gets free Actions minutes, so
making it public is what fixed it. A closed-and-reopened run re-runs it.

The signature is the empty step list. A job that ran and failed has steps,
and logs; a job that never started has neither:

```bash
gh api repos/greysquirr3l/sparklemotion/actions/runs/<run id>/jobs \
  --jq '.jobs[] | {name, conclusion, steps: [.steps[] | .name]}'
```

An empty `steps` array on every job means billing, not code.
