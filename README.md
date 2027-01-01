# hfscope

**Inspect the layout of a checkpoint without reading its tensor values.** hfscope is a Rust inspector for Hugging Face artifacts. The current CLI works on one local Safetensors file: it reads the length prefix and JSON header, checks the declared tensor offsets against the file layout, and prints a tensor table sorted by name.

[Run the demo](#try-the-two-tensor-demo) · [Preview the field guide](#open-the-byte-layout-field-guide) · [Read the design](TDD.md)

![Safetensors demo in section: read an 8-byte length prefix and N bytes of JSON, then stop before the 16-byte tensor payload. Schematic, not to scale.](docs/file-section.svg)

## Try the two-tensor demo

From a checkout of [dfbustosus/hfscope](https://github.com/dfbustosus/hfscope) with a current stable Rust toolchain:

```sh
cargo run --locked -- inspect --demo
```

The demo is synthetic and bundled; you don't need a checkpoint or Hub account. The first build may need to download Rust dependencies. The inspector reports:

```text
JSON header bytes: 120
Metadata bytes read: 128
Payload bytes described: 16
Payload bytes read: 0
```

Here is how to read its tensor table:

| Tensor | Dtype | Shape | Byte range in payload |
| --- | --- | --- | --- |
| `bias` | `F32` | `[2]` | `[0, 8)` |
| `weight` | `F16` | `[2, 2]` | `[8, 16)` |

`bias` takes two 4-byte slots; `weight` takes four 2-byte slots. Both end offsets are **exclusive**. Together the tensors describe **16 bytes of payload; none of those bytes are read**.

## Inspect a file

Replace the example path with a local regular file, not a directory, shard index, or Hub URL:

```sh
cargo run --locked -- inspect path/to/model.safetensors
```

Read the report as three distinct counts:

| Count | How to interpret it |
| --- | --- |
| JSON header bytes | `N`, the header length encoded in the first eight bytes. |
| Metadata bytes read | `8 + N`: the prefix **and** the JSON header. |
| Payload bytes described | The length of the tensor data region. Tensor offsets start at zero **in this region**, not at the beginning of the file. |

For example, if a copy ends before the last tensor does, `inspect` reports a `SAF-001` length mismatch and exits unsuccessfully. It also rejects gaps, overlaps and tensor sizes inconsistent with shape and dtype. A complete layout does **not** establish that the stored numbers are correct: replacing a weight value without changing its length is invisible to this check.

This first slice accepts up to 64 MiB of header, 100,000 tensors, 64 dimensions per tensor and 16,384 metadata pairs. Unsupported dtypes are reported, not guessed. Hub inspection, sharding, GGUF, diff/fit/lock/audit and a local Studio are **design goals**, not available interfaces. See [the technical design](TDD.md) for the contracts and verification plan.

## Open the byte-layout field guide

Open `docs/index.html` directly from your checkout to explore the illustrated demo, or serve just the static guide on loopback from the repository root:

```sh
python3 -m http.server 8000 --bind 127.0.0.1 --directory docs
```

Visit <http://127.0.0.1:8000/>; stop the preview with `Ctrl-C`. No site build, JavaScript, or external assets are needed.

**GitHub Pages setup (maintainers):** Select **Settings → Pages → Build and deployment → Source → GitHub Actions**. [Publish field guide](.github/workflows/pages.yml) deploys `docs/` on pushes to `main` that change the guide or the Pages workflow itself. For a manual deployment, select that workflow under **Actions → Run workflow** and choose `main`. After a successful deployment the default site address is <https://dfbustosus.github.io/hfscope/>. Local preview does not deploy anything.

## Work on hfscope

```sh
cargo fetch --locked
cargo fmt --check
cargo clippy --locked --offline --all-targets -- -D warnings
cargo test --locked --offline
```

The [read-boundary test](tests/format.rs) presents a synthetic 10 GiB payload without allocating it. Its reader fails if the parser requests even one byte past the header.

**Develop with agents:** [Start the team in OpenCode, Claude Code, Codex or Antigravity](agents/README.md). The same seven roles and [handoff format](agents/handoff.md) work across clients.

[Source repository](https://github.com/dfbustosus/hfscope) · [Apache License 2.0](LICENSE)
