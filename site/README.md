# The Sparklemotion documentation site

Astro and Starlight. The site is the public face of the documents in
`../docs/`: the quickstart, the guides, and the pages an AI agent should read
before changing anything.

## Develop

```bash
pnpm install
pnpm dev          # http://localhost:4321/sparklemotion/
```

Node 22.23.4 or newer, and pnpm 11.25.0. The pnpm version is pinned in the
`packageManager` field of `package.json`; corepack reads it, so
`corepack enable` gives you the version CI uses.

## Build

```bash
pnpm build        # syncs the documents, then outputs to ./dist
pnpm check        # syncs the documents, then type-checks with tsc
pnpm preview      # serve dist locally
```

`pnpm check` runs `tsc --noEmit --runExternalCode` rather than `astro check`: Astro's checker
refuses TypeScript 7, and `@astrojs/ts-content-mapper` is registered in `tsconfig.json` so `tsc`
reads `.astro` files itself.

`pnpm build` and `pnpm check` both run `scripts/sync-docs.mjs` first. That
script copies four documents out of `../docs/` into
`src/content/docs/guides/`, gives them the frontmatter Starlight wants, and
rewrites the links between them. The generated pages are not in git: the
support matrix is written by a test, so a copy kept here would drift from the
file the test writes.

| Generated page | From |
| --- | --- |
| `guides/html-macro.md` | `docs/html-macro.md` |
| `guides/css-support.md` | `docs/css-support-matrix.md` |
| `guides/css-shim.md` | `docs/css-shim.md` |
| `guides/scroll-snap.md` | `docs/scroll-snap.md` |

The pages under `src/content/docs/getting-started/`, `guides/wiring.md`,
`guides/index.md` and `for-agents/` are written here, not generated.

The sidebar is written out in `astro.config.mjs`, one line per page, in the order a
reader should take them. A new page is a line there as well as a file.

## The look

Industrial: monochrome, flat, hairline borders, sharp corners, dense type.
Inter is self-hosted through `@fontsource/inter`, so the page asks no third
party for a font. The accent is charcoal.

Only the Latin subset is shipped, and one face per weight. The package also has
Cyrillic, Greek and Vietnamese, and the site is English, so those are most of a
megabyte in the deployed bundle that no reader ever downloads. One face per
weight matters: the subset stylesheets carry no `unicode-range`, so a second
face for the same weight would match every character and the last one declared
would win.

- `src/styles/brand.css` sets the palette and the type.
- `src/styles/custom.css` sets the components.
- `src/styles/fonts.css` loads Inter.

Starlight's own colours are still there under the names (`--sl-color-gray-6`
and friends), and the palette flips with the theme, so a rule written once
works in light and dark.

## Deploy

The site is **not published yet**. The repository is private, and the decision
is to publish when the project goes public.

```bash
pnpm run deploy          # build, rsync, commit, push, then check the live URL
pnpm run deploy:dry      # the same, without pushing
```

The deploy script is [scripts/deploy-docs.sh](./scripts/deploy-docs.sh). It
reads its config from the `deploy-docs` field of `package.json`, so the same
script works across projects, builds the site, rsyncs `dist/` into the
configured subdirectory of the working gh-pages clone, commits, pushes, and
then polls the live URL.

The commit it makes names the source commit it published, for example
`deploy: publish site from greysquirr3l/sparklemotion@4cf64f1 (main)`. The site
is a directory inside the repository rather than a repository of its own, so
the script asks git where it is instead of looking for a `.git` beside it.

It expects a working clone of the pages repo at `../../../greysquirr3l.github.io`
(`/home/ncampbell/Projects/greysquirr3l.github.io` here). Clone it if it is not
there:

```bash
git clone https://github.com/greysquirr3l/greysquirr3l.github.io.git
```

The script drops a `.nojekyll` file into the pages repo on the first run. It is
required: GitHub Pages runs Jekyll by default, and Jekyll silently skips
directories that start with `_`, which is where Astro emits its bundled
JavaScript and CSS.

| flag | purpose |
| --- | --- |
| `--rebuild` | force a fresh build even if `dist/` is current |
| `--no-push` | stage but neither commit nor push |
| `--skip-build` | deploy the existing `dist/` without rebuilding |
| `--no-poll` | skip the live-URL check after pushing |
| `--message MSG` | override the commit message |
| `--subdir NAME` | override the target subdir in the pages repo |
| `--pages-repo PATH` | override the path to the gh-pages clone |

### Pages-source conflict

GitHub Pages can only have one source per URL. If the source repository has
Pages enabled, its Pages config shadows the user-pages repo and the deployed
site answers 404 with "Site not found", even though the files are in the repo
and the build succeeded. The deploy script detects this on the fourth 404 and
says what to run:

```bash
gh api -X DELETE repos/greysquirr3l/sparklemotion/pages
```

## The pages

| Page | What it is |
| --- | --- |
| `getting-started/installation.md` | The crate, the GPUI pin, the toolchain, the features. |
| `getting-started/quickstart.md` | A window holding one document. |
| `getting-started/modes.md` | The `html!` macro, a document, and mixing them. |
| `getting-started/examples.md` | What each example in the repository shows, and how to run it. |
| `guides/index.md` | The map of the guides, and which one to read first. |
| `guides/wiring.md` | The handle, the events, the edits a Rust side makes. |
| `for-agents/working-agreement.md` | The rules this repository follows. |
| `for-agents/preflight.md` | What to run before a commit. |
| `for-agents/known-gaps.md` | What the engine does not do yet. |
| `public/llm.txt` | The map of the site, for an agent that reads it first. |
