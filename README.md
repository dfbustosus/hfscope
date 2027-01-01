![hfscope — a copper sight line picks out the top sheet of a layered file.](docs/assets/masthead.svg)

[![Rust CI on main](https://github.com/dfbustosus/hfscope/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/dfbustosus/hfscope/actions/workflows/ci.yml?query=branch%3Amain)
[![Rust edition: 2021](docs/assets/edition.svg)](Cargo.toml)
[![Format: Safetensors](docs/assets/format.svg)](docs/cli.md#reading-a-report)
[![Input: local or public Hub](docs/assets/inputs.svg)](docs/cli.md#invocation)
[![License: Apache-2.0](docs/assets/license.svg)](LICENSE)

# Inspect the header, not the weights

**hfscope** checks whether the tensors declared in a Safetensors header account for the whole file. Give it a local checkpoint or one file in a public Hugging Face model repo. It lists each tensor’s name, dtype, shape and byte range without loading its values.

**[Quick start ↓](#try-the-two-tensor-demo)** · [Local file](#inspect-a-local-file) · [Public Hub file](#inspect-a-public-hub-file) · [Documentation](#documentation)

## Try the two-tensor demo

Build from source with current stable Rust and Cargo. You’ll also need a native C/C++ toolchain and linker for AWS-LC; some targets need CMake. The first build may download dependencies.

```sh
git clone https://github.com/dfbustosus/hfscope.git
cd hfscope
cargo build --locked
cargo run --locked --offline -- inspect --demo
```

The demo runs offline. Its 8-byte prefix and 120-byte JSON header describe 16 bytes of tensors. **The first unread file byte is 128** — the start of the payload.

<details>
<summary><strong>Compare your result</strong> · two tensors, zero payload bytes read</summary>

```text
Safetensors inspection (bundled demo)
JSON header bytes: 120
Metadata bytes read: 128
Payload bytes described: 16
Payload bytes read: 0

NAME      DTYPE  SHAPE   PAYLOAD RANGE [start, end)
"bias"    F32    [2]     [0, 8)
"weight"  F16    [2, 2]  [8, 16)
```

`weight` begins at byte 8 **of the payload**, not byte 8 of the file. Add 128 to its offsets: it occupies file bytes 136 through 143. The end offset, 144, is excluded.

</details>

## Inspect a local file

```sh
cargo run --locked -- inspect path/to/model.safetensors
```

Use a regular file, not a directory or shard index. If the copy ends halfway through the last tensor, the layout check fails.

> [!NOTE]
> A valid layout doesn’t verify the weights. Changing a value in place can leave every offset intact. To verify the contents, compare a full-file checksum against a trusted digest.

## Inspect a public Hub file

Replace the placeholders with the owner, model repository, revision and relative filename. Omit `@REV` to inspect the repository’s `main` revision.

```text
cargo run --locked -- inspect hf://OWNER/REPO@REV/path/to/file.safetensors
```

The CLI resolves the revision to a commit, then requests only the file prefix and header from that commit. If the server ignores a range request, the CLI refuses the full download. The Hub path has been tested with loopback fixtures, not verified against a live Hub or CDN.

## Documentation

| If you want to… | Start here |
| --- | --- |
| Trace a byte from the header to a tensor | [Illustrated field guide](docs/index.html) — open `docs/index.html` in a browser from your checkout. |
| Interpret a counter or handle a failed inspection | [CLI reference](docs/cli.md) — syntax, limits, diagnostics and exit status. |
| Inspect from Rust | [Library entry point and reader example](src/lib.rs). After building, run `cargo doc --locked --offline --no-deps --open` for the local API reference. |
| Work on the inspector | [Contributing](CONTRIBUTING.md) for setup and checks; [technical design](TDD.md) for the read contract and verification plan. |
