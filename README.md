# hfscope

**Inspect the layout of a checkpoint without reading its tensor values.** Give hfscope one local Safetensors file or name a file in a public Hugging Face model repository. The CLI reads the length prefix and JSON header, checks the declared tensor offsets against the file layout, and prints a tensor table sorted by name.

[Run the demo](#try-the-two-tensor-demo) · [Inspect a public Hub file](#inspect-a-public-hub-file) · [Preview the field guide](#open-the-byte-layout-field-guide) · [Read the design](TDD.md)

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

Replace the example path with a local regular file, not a directory or shard index:

```sh
cargo run --locked -- inspect path/to/model.safetensors
```

Use `inspect -- <path>` to force a literal local path, including one beginning with `-` or `hf://`. Read the local report as three distinct counts:

| Count | How to interpret it |
| --- | --- |
| JSON header bytes | `N`, the header length encoded in the first eight bytes. |
| Metadata bytes read | `8 + N`: the prefix **and** the JSON header. |
| Payload bytes described | The length of the tensor data region. Tensor offsets start at zero **in this region**, not at the beginning of the file. |

For example, if a copy ends before the last tensor does, `inspect` reports a `SAF-001` length mismatch and exits unsuccessfully. It also rejects gaps, overlaps and tensor sizes inconsistent with shape and dtype. A complete layout does **not** establish that the stored numbers are correct: replacing a weight value without changing its length is invisible to this check.

Both sources accept up to 64 MiB of header, 100,000 tensors, 64 dimensions per tensor and 16,384 metadata pairs. Unsupported dtypes are rejected, not guessed. Shard indexes, GGUF, diff/fit/lock/audit and a local Studio are **design goals**, not available interfaces. See [the technical design](TDD.md) for the contracts and verification plan.

## Inspect a public Hub file

These are **syntax templates**, not sample repositories. Replace `OWNER`, `REPO` and `path/to/file.safetensors`; use the first form for `main`, or replace `REV` with a branch, tag or full commit ID:

```text
cargo run --locked -- inspect hf://OWNER/REPO/path/to/file.safetensors
cargo run --locked -- inspect hf://OWNER/REPO@REV/path/to/file.safetensors
```

The lowercase `hf://` prefix selects Hub inspection. The descriptor is at most 4,096 bytes. Each component (owner, repo, revision, and each path segment) is 1–255 ASCII letters, digits, `.`, `_` or `-`; `.` and `..` alone are forbidden. Use a relative path ending in lowercase `.safetensors`. Nested directories are allowed, but the revision is a single component. No credentials, query, fragment, percent escapes or custom origin. The client is anonymous: no private/gated access, Hub token lookup, cookies, proxy or cache.

**What the counts mean.** One metadata GET resolves the revision to an immutable 40- or 64-digit hexadecimal commit and gets the size of the uniquely named file. The two artifact GETs start at that commit: request `bytes=0-7`, decode a nonzero header length `N` that fits the file and the cap, then request `bytes=8-(7+N)` (inclusive). For `N = 1024`, the second range ends at byte 1031; byte 1032 is not requested.

| Remote report field | What it measures |
| --- | --- |
| Hub metadata JSON body bytes read | Bytes actually read from the revision API’s JSON response, **separate from** the Safetensors file. |
| Artifact bytes read (prefix + header) | Bytes delivered to the inspector from the range bodies: `8 + N` on success, at most 8 bytes + 64 MiB. `JSON header bytes` is just `N`, including padding. |
| HTTP GETs / GETs with Range / redirect hops followed | All GETs across origins; the subset carrying Range; redirects followed. Without redirects these counts are `3 / 2 / 0`. Do not add the hops to the total. |

These are **application reads, not physical bytes on the wire**. They exclude HTTP heads, redirect bodies, TLS overhead and socket read-ahead. For a valid file, the requested ranges exclude the tensor payload. A peer can still send unsolicited bytes. A pinned commit and matching layout do not authenticate weight values or verify a payload digest.

**What can be refused.** Even a public model can fail inspection if its metadata, storage origin or HTTP framing is unsupported:

- The model metadata must match the repo and commit, and supply one exact sibling path with its own integer byte size (`lfs.size` alone is insufficient). Metadata redirects must stay on the Hub. Artifact redirects may also reach the allowlisted HTTPS storage origins `cas-bridge.xethub.hf.co`, `cdn-lfs.hf.co` and `cdn-lfs-us-1.hf.co`. Conflicting commit, size or validator claims stop the read.
- The **30-second budget** is for the whole inspection, including redirects and body reads, not per GET. Late results are rejected; synchronous parsing is not preempted. At most five redirect hops per logical GET; no retry with a full download. Each HTTP response head is limited to 64 KiB. The metadata `200` body may be at most 4 MiB with `Content-Length`, or **strictly less** than 4 MiB when delimited by connection close.
- Each final artifact response must be `206` with a single exact `Content-Range` (including the resolved file size) and matching `Content-Length`. A `200` instead of the requested range is a failure. This HTTP/1.x client rejects informational responses, non-identity content encodings, declared trailers and multipart responses. Chunked transfer is accepted only on an HTTP/1.1 redirect with no `Content-Length`; its body is never consumed.

**Exit status:** `0` for success/help, `1` for input, network, validation or output failure, `2` for invalid arguments (including malformed `hf://` descriptors, rejected before networking). A closed stdout pipe is treated as success. Inspection failures print a diagnostic on stderr and no table on stdout. For example, an ignored Range yields the following redacted diagnostic, not a request URL, signed query or response body:

```text
hfscope: invalid Hub response or remote Safetensors file
```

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

The [read-boundary test](tests/format.rs) presents a synthetic 10 GiB payload without allocating it. Its reader fails if the parser requests even one byte past the header. [CLI tests](tests/cli.rs) exercise the binary locally; [dispatch fixtures](src/main.rs) inject remote success and failure without contacting a service. [Transport tests](src/transport/hub/tests.rs) use loopback HTTP origins to check pinned ranges, byte counts, redirects, credential isolation, malformed responses, deadlines and cancellation. They do not verify live Hub/CDN or production TLS compatibility, measure latency, or count physical traffic. `cargo --offline` controls dependency access, not network access by an invoked program.

**Develop with agents:** [Start the team in OpenCode, Claude Code, Codex or Antigravity](agents/README.md). The same seven roles and [handoff format](agents/handoff.md) work across clients.

[Source repository](https://github.com/dfbustosus/hfscope) · [Apache License 2.0](LICENSE)
