# hfscope

**Inspect a Safetensors checkpoint without loading its weights.** Before handing a file to an inference runtime, check whether every declared tensor fits and whether the last tensor ends where the file does. `hfscope` reads the header and lists each tensor’s name, dtype, shape and byte range. It works on one local file or one file in a public Hugging Face model repository.

[Quick start](#try-the-two-tensor-demo) · [Hub inspection](#inspect-a-public-hub-file) · [CLI reference](docs/cli.md)

## Try the two-tensor demo

Clone **`m2-hub-inspection`**; the default `main` branch does not contain the CLI. You’ll need current stable Rust and Cargo, plus a native C/C++ toolchain and linker for the AWS-LC dependency used by `ureq`/`rustls`. Some targets also need CMake.

```sh
git clone --branch m2-hub-inspection --single-branch https://github.com/dfbustosus/hfscope.git
cd hfscope
cargo build --locked
cargo run --locked --offline -- inspect --demo
```

The first build may download dependencies. The demo itself runs offline with a bundled synthetic checkpoint:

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

`weight` starts at byte 8 **of the payload**, not byte 8 of the file. In this demo the prefix and header occupy 128 bytes, so `weight` occupies file bytes 136 through 143.

![Bundled demo: the inspector reads the 8-byte prefix and JSON header, then stops before the 16-byte payload.](docs/file-section.svg)

For a walkthrough of the file layout, open the [illustrated field guide](docs/index.html) in a browser from your checkout.

## Inspect a local file

```sh
cargo run --locked -- inspect path/to/model.safetensors
```

Use the path to a regular file, not a directory or shard index. If a copy ends halfway through the last tensor, the layout check fails: don’t load that copy. If a weight changed without changing the file length, the same check can pass. To verify the contents, compare a full-file checksum against a trusted digest instead.

## Inspect a public Hub file

Replace the placeholders with the owner, model repository, revision and relative filename. Omit `@REV` to inspect the repository’s `main` revision.

```text
cargo run --locked -- inspect hf://OWNER/REPO@REV/path/to/file.safetensors
```

The CLI resolves the revision to a commit, then requests only the file prefix and header from that commit. If the server ignores a range request, the CLI refuses the full download. The Hub path has been tested with loopback fixtures, not verified against a live Hub or CDN.

[CLI reference: inputs, limits and exit status](docs/cli.md) · [Technical design](TDD.md) · [Contributing](CONTRIBUTING.md) · [Apache-2.0 license](LICENSE)
