# Contributing to hfscope

## Where a change belongs

| If you are changing… | Start here |
| --- | --- |
| CLI syntax, source selection or exit status | [`src/main.rs`](src/main.rs) dispatches to the SDK or Hub inspector and handles usage, diagnostics and broken pipes. |
| Report text, counters or tensor rows | [`src/cli_output.rs`](src/cli_output.rs) writes completed local and Hub inspections to a writer. It does not open files or make requests. |
| Rust SDK entry points or local input handling | [`src/lib.rs`](src/lib.rs) exports the API; [`src/local.rs`](src/local.rs) checks regular files, gets the opened file's length and counts bytes delivered to the parser. |
| How header length, tensor widths or offsets are validated | [`src/formats.rs`](src/formats.rs). Local and remote inspection share this parser. |
| How a public file is selected or fetched | [`src/transport/hub.rs`](src/transport/hub.rs) for the operation, [`metadata.rs`](src/transport/hub/metadata.rs) for revision resolution and [`http.rs`](src/transport/hub/http.rs) for bounded GETs. |

When changing behavior, start with a failing offline test at the boundary that owns it:

- Keep file and reader inspection on the same parser path. In [`tests/local_sdk.rs`](tests/local_sdk.rs), compare their reports and count bytes with a short reader that rejects payload reads.
- Keep raw tensor names in the report; escape them when writing rows. Check row order, control characters and stdout/stderr in [`tests/cli.rs`](tests/cli.rs).
- Inject Hub results in the dispatch tests in [`src/main.rs`](src/main.rs). Map failures through [`hub::diagnostic`](src/transport/hub/error.rs); don't print a raw HTTP error or signed URL.

Make one commit per changed file; don’t use a squash merge if the individual commits need to be preserved.

## Build and test

Start with the [source checkout and build prerequisites](README.md#try-the-two-tensor-demo). From the repository root, fetch the locked dependencies once if they are not already cached (this may require network access):

```sh
cargo fetch --locked
```

Run the [Rust CI checks](.github/workflows/ci.yml) locally:

```sh
python3 -B scripts/test_check_docs.py
python3 -B scripts/check_docs.py
cargo fmt --all -- --check
cargo check --locked --offline --all-targets
cargo clippy --locked --offline --all-targets -- -D warnings
cargo test --locked --offline
RUSTDOCFLAGS="-D warnings" cargo doc --locked --offline --no-deps
cargo run --locked --offline -- inspect --demo
```

The offline Python check covers the README, this guide, TDD, CLI reference and field guide. Use single-line Markdown links/images (including linked badges) with plain URLs inline or in reference definitions. Encode spaces and parentheses in paths. Local URLs, including HTML `href`, `src` and each `srcset` candidate, must resolve to files; use child paths from the published guide. Fragments must match simple ATX (`#`) headings or HTML IDs on the checked pages. Images need nonblank alt text; a decorative HTML image inside a link with its own text may use `alt=""`. Referenced local SVGs must parse as SVG XML. External URLs are never fetched. This is not a full Markdown renderer, HTML/CSS validator or accessibility audit.

For `srcset`, separate plain image URLs with a comma and space. Each may have one positive width (`520w`) or density (`1.5x`) descriptor. Encode literal commas as `%2C`; data URLs are unsupported. The check validates targets, not viewport selection or `sizes`.

The [format tests](tests/format.rs) include a reader describing a 10 GiB payload without allocating it; the test fails if the parser requests a payload byte. [CLI tests](tests/cli.rs) exercise the binary, [dispatch tests](src/main.rs) inject remote results, and [range tests](tests/ranges.rs) check the requested intervals in memory. [Transport tests](src/transport/hub/tests.rs) use loopback origins for pinned reads, redirects, counters, credential isolation, malformed responses, deadlines and cancellation.

`--offline` restricts Cargo’s dependency access, not the programs Cargo runs. Keep routine checks independent of external services. The tests do not verify live Hub/CDN or production TLS compatibility, measure latency or count physical traffic. See the [design and release criteria](TDD.md) for separate verification gates.

## Preview the field guide

Open `docs/index.html` directly in a browser. The guide needs no build step, JavaScript or external assets. To preview over HTTP instead, run this from the repository root:

```sh
python3 -m http.server 8000 --bind 127.0.0.1 --directory docs
```

Visit <http://127.0.0.1:8000/> and stop the preview with `Ctrl-C`. Neither preview method publishes anything.

## Publish the field guide (maintainers)

The [Publish field guide workflow](.github/workflows/pages.yml) uploads `docs/`, not the repository root. It must be present on `main` along with the guide before it can deploy. Select **Settings → Pages → Build and deployment → Source → GitHub Actions**. A push to `main` changing `docs/**` or the workflow triggers deployment. For an authorized manual deployment, choose **Actions → Publish field guide → Run workflow** and select `main`; the upload job skips other branches. Use the URL reported by the successful deployment. Publishing the guide does not release the CLI.

If `upload` succeeds but `deploy` reports **Failed to create deployment (status: 404)**, check the [repository’s Pages settings](https://github.com/dfbustosus/hfscope/settings/pages) before changing the HTML or CSS. A successful artifact upload alone does not make the guide public.

## Optional: agent-assisted development

See the [agent setup guide](agents/README.md) and [handoff format](agents/handoff.md) if you use the repository’s agent roles. They are not required to build or test the CLI.
