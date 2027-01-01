# Contributing to hfscope

## Where a change belongs

| If you are changing… | Start here |
| --- | --- |
| Which files or arguments the CLI accepts, or what users see | [`src/main.rs`](src/main.rs) for dispatch and output; [`src/transport/hub/error.rs`](src/transport/hub/error.rs) for safe Hub diagnostics. Never print a raw HTTP error or signed URL. |
| How header length, tensor widths or offsets are validated | [`src/formats.rs`](src/formats.rs). Local and remote inspection share this parser. |
| How a public file is selected or fetched | [`src/transport/hub.rs`](src/transport/hub.rs) for the operation, [`metadata.rs`](src/transport/hub/metadata.rs) for revision resolution and [`http.rs`](src/transport/hub/http.rs) for bounded GETs. |

Start behavior changes with a failing offline test. Make one commit per changed file; don’t use a squash merge if the individual commits need to be preserved.

## Build and test

Start with the [implementation branch and build prerequisites](README.md#try-the-two-tensor-demo). From the repository root, fetch the locked dependencies once if they are not already cached (this may require network access):

```sh
cargo fetch --locked
```

Run the [Rust CI checks](.github/workflows/ci.yml) locally:

```sh
cargo fmt --all -- --check
cargo check --locked --offline --all-targets
cargo clippy --locked --offline --all-targets -- -D warnings
cargo test --locked --offline
cargo run --locked --offline -- inspect --demo
```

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

## Optional: agent-assisted development

See the [agent setup guide](agents/README.md) and [handoff format](agents/handoff.md) if you use the repository’s agent roles. They are not required to build or test the CLI.
