# hfscope · technical design and release criteria

**Current state:** the unpublished Rust CLI inspects local Safetensors files and implements anonymous inspection of one named file at a public Hugging Face model revision. The HTTP path has passed two-origin loopback tests, not a live Hub compatibility check. **First release target:** demonstrate local/remote report parity on a pinned public fixture and pass the release gates in §6.

This is the engineering contract, not an announcement. “Implemented” means there is code and a regression test in this repository. “Planned” requirements describe how to earn the next milestone; they are not available CLI options. [Run the current demo](README.md#try-the-two-tensor-demo) or go to the [release checklist](#6-delivery-and-release-checklist).

## 1. Scope and evidence

The question `inspect` answers is **“Do these tensor descriptors account for the bytes in this file?”** A positive result is useful before loading a model. It is not evidence of correct values, authenticity, training quality, usable weights on a particular device, or safety to execute.

| Capability | Status | Evidence or boundary |
| --- | --- | --- |
| Local `inspect <path>` and `inspect --demo` | Implemented | [CLI](src/main.rs), [command tests](tests/cli.rs). A local regular file is opened unbuffered; its length comes from the open handle. The report is relative to that observed length, not a snapshot of a file being modified. |
| Local inspection from Rust | Implemented in the source crate | [`inspect_file` and `inspect_reader`](src/local.rs) return a layout report and the observed application byte count. [Downstream API tests](tests/local_sdk.rs) exercise both without the binary or Hub. |
| Bounded header reads and contiguous layout checks | Implemented | [Parser](src/formats.rs), [format tests](tests/format.rs). One synthetic reader describes 10 GiB of payload and fails the test if the parser asks for a byte beyond the header. |
| Exact-range inspection of a sized source | Implemented in the library | [Range adapter](src/transport.rs), [offline tests](tests/ranges.rs). The caller supplies bytes for inclusive intervals; no HTTP or Hub access is involved. |
| Public, single-file remote inspection | Implemented; loopback verified | [CLI syntax and restrictions](README.md#inspect-a-public-hub-file), [Hub client](src/transport/hub.rs), [recorded-request tests](src/transport/hub/tests.rs). No live Hub or production CDN interoperability claim. |
| Cross-file analysis, policy and interactive tools | Deferred | §4 lists the evidence each would need. The [static field guide](docs/index.html) is documentation, not a web inspector. |

The local demo's 120-byte header yields **128 bytes read** (8-byte prefix included) and **16 payload bytes described, 0 read**. Those are application reads for that fixture, not a network measurement. No latency or throughput target is claimed.

## 2. Component boundaries

| Owner | Input → output | What stays outside |
| --- | --- | --- |
| Formats · [`formats::inspect`](src/formats.rs) | `Read` positioned at zero + whole file length (`u64` bytes) → validated `Report` or `InspectError` | No paths, URLs, cache writes or policy decisions. Preserve raw tensor names. |
| Local source · [file/reader SDK](src/local.rs) | Regular file path or sized reader → `LocalInspection { report, bytes_read }` | Open and size the file or count a reader’s delivered bytes. Do not parse descriptors again, apply model-specific policies or print to a terminal. |
| Interface · [CLI](src/main.rs) | Local path, `hf://` descriptor or built-in demo → name-sorted table on stdout; diagnostic on stderr | No partial success table on inspection failure. Exit `0` on successful inspection, `1` on input/inspection failure, `2` on invalid CLI syntax. Escape untrusted names and diagnostics. |
| Transport · [HTTP client](src/transport/hub/http.rs) | Public repo, revision and file path → pinned identity, whole file length, bounded prefix/header bytes and read counters | Do not interpret tensor descriptors. Reuse the same format validation as the local path; do not give the parser an HTTP stream that can read ahead into the payload. |

Keep `#![forbid(unsafe_code)]` in the crate. The local reader and `transport::inspect_ranges` use the same prefix check, allocation limit and descriptor parser (`formats::inspect_with`). Both must agree on the tensor report for the same fixture; source and transfer accounting can differ.

## 3. Remote Safetensors contract

**Read the eight-byte prefix first. Do not speculate.** A 64 KiB first request for a file with a 1 KiB header would extend 64,504 bytes into the payload if enough data followed. One fewer round trip is not worth breaking the inspection contract.

1. **Resolve once.** Take an explicit model repo and one relative artifact path, default the revision to `main`, and resolve the requested revision to a full hexadecimal commit OID (40 or 64 digits). Obtain the selected file's size `S` from bounded Hub metadata for that same revision. If identity, size or file selection is missing or ambiguous, stop. Validate path components and construct URLs from segments; reject absolute paths, traversal, ambiguous encodings and user-supplied origins. Both range requests start from the same commit-qualified Hub path, never the floating ref.
2. **Prefix.** Require `S >= 8`. Issue `Range: bytes=0-7`. Decode the eight returned bytes as unsigned little-endian `N`. Reject `N == 0`, `N > 64 MiB` or `N > S - 8` **before** a header allocation or second request. `N` includes JSON padding and excludes the prefix. Check arithmetic before converting to platform sizes.
3. **Header.** Issue `Range: bytes=8-(7+N)` (inclusive HTTP endpoints). Pass the prefix and exactly `N` header bytes, with whole file length `S`, to the format validator. The payload starts at file offset `8 + N`; its declared length is `S - 8 - N`. Example: `N = 1024` → `bytes=0-7`, `bytes=8-1031`, then **stop**. No read at 1032 and no third “verification” read.

**Validate every response before accepting its body.** Send `Accept-Encoding: identity`; disable automatic decompression and redirects. For each final artifact response require `206`, a single `Content-Range: bytes start-end/S` exactly matching the requested interval and total, and identity encoding. For this first client require an unambiguous `Content-Length` equal to that interval's length; unsupported framing is an error, not a fallback. Reject an ignored range (`200`), multipart, inconsistent metadata, short body or framing error. A `200` is normal for the separate Hub metadata request. Never drain a rejected artifact body or substitute a full GET. Bind both reads to the resolved artifact: if supplied size, commit or object validators conflict, discard the inspection. ETags are opaque validators, not necessarily payload digests.

**Redirects and credentials.** Follow only supported redirects manually; revalidate scheme, authority and port at every hop. Use the fixed HTTPS Hub origin and an explicit, reviewed allowlist of HTTPS storage origins; do not follow arbitrary origins, URL userinfo or HTTPS downgrades. Reissue only the necessary range and representation headers. The first release is anonymous: no token lookup, Authorization, cookies or forwarding ambient credentials. Redact signed locations, queries and raw response bodies even on errors. A future gated-model client must prove with a two-origin test that credentials never reach storage before enabling authentication.

**Resource policy for the first remote client.** One artifact, sequential requests, no automatic retries, at most five redirects per logical request and a 30 s deadline for the whole inspection, including body reads. Cap the Hub metadata body at 4 MiB and each response header block at 64 KiB; cap accepted artifact body bytes at `8 + 64 MiB` in total. Reserve/check budgets before allocation and requests, not after accumulating a response. Exceeding a limit, timeouts and cancellation terminate the operation without a successful report or persistent writes. These are initial limits for testing, not performance measurements.

**What “no payload” means.** For valid Safetensors, the two requested intervals exclude tensor data. With compliant responses, the accepted artifact body is exactly `8 + N` bytes. Record method/range counts, redirect hops, body bytes delivered to the application (Hub metadata separately from artifact bytes), header bytes parsed, and payload length described. A peer can send unsolicited bytes or lie about the prefix; HTTP/TLS/OS buffers can receive them before rejection. Do **not** claim zero physical wire bytes on that path or report requested length as measured transfer. On failure show an incomplete result, never a reassuring “0” for an unknown count.

## 4. Format and analysis contracts

**Safetensors today.** The header cap is **64 MiB inclusive**, not a target allocation and not a bound on total process memory. Further limits are 100,000 tensors, rank 64 and 16,384 string metadata pairs. Require a typed descriptor per unique tensor name; reject invalid JSON, duplicate keys and unsupported storage types. See [`expected_bytes`](src/formats.rs) for the implemented widths. A scalar (`[]`) has one element; a zero dimension has none.

**`SAF-001` layout invariant.** Offsets are half-open `[start, end)` **relative to the payload**, not to byte zero of the file. Checked shape product × dtype width must equal `end - start`. Sort by `(start, end)` and require each start to equal the previous end, beginning at zero (empty tensors may share a boundary). The final end must equal `S - 8 - N`. This rejects reversed spans, gaps, overlaps and unindexed or missing bytes. Two files with different values but the same valid layout are indistinguishable to this check.

**Deferred work, in dependency order.** None of the following blocks the first release:

| Extension | Contract to establish before exposing it |
| --- | --- |
| Shard index and immutable cache | Match each indexed name to exactly one descriptor in the named shard at the same commit. Bound aggregate bytes, descriptors, shard count and concurrency. Cache only fully validated results via atomic replacement, scoped by format/schema version, origin, repo, commit and artifact identity; never interpolate untrusted paths or persist signed URLs. A cache hit is not a fresh remote check. |
| GGUF and structural `diff` | Start with local v2/v3 fixtures; verify byte order, metadata counts, alignment and per-row quantization block sizes against a documented format revision. GGUF lacks the Safetensors length prefix: **do not** inherit its remote read guarantee. Preserve raw names; report unsupported mappings or collisions as unknown. Check shapes, declared tied embeddings, dtype and tokenizer/config drift. These are structural differences or risks, not detected numerical corruption. |
| Hardware `fit` | Separate measured-on-disk tensor bytes from estimated device allocations. For dense attention KV, state batch, tokens, layers, KV heads, head dimension and bytes/element; include both K and V. MLA and other layouts need their own tested formulas. Label scratch space, allocator overhead and backend assumptions. Never promise that a model will run from header inspection alone. |
| `hf.lock` and `audit` | Version the schema; serialize deterministically. Distinguish commit OIDs, opaque object identifiers, provider-reported digests and locally verified bytes. Header-only mode cannot verify a full payload digest. Use static metadata only for pickle/ZIP or remote-code indicators. Incomplete scans are *indeterminate*, not passes. Test clean, findings and indeterminate/error outcomes and SARIF locations before offering a CI gate. |
| TUI, local Studio and stdio MCP | Reuse the same validated reports, limits, cancellation and redaction. No new access to files, credentials or network merely because inspection is invoked from another interface. |

## 5. Verification plan

Use [the checked-in Rust workflow](.github/workflows/ci.yml) for the baseline. `cargo fetch --locked` may need network access once; after dependencies are present, run:

```sh
cargo fmt --check
cargo clippy --locked --offline --all-targets -- -D warnings
cargo test --locked --offline
cargo run --locked --offline -- inspect --demo
```

The current suite covers local reads, CLI dispatch, R1 in-memory range callbacks and R2 loopback HTTP. R3 and the separately authorized R4 live check remain open.

| Gate | Test or measurement | Pass condition |
| --- | --- | --- |
| R1 · range contract | Synthetic sized source, 1 KiB header; also zero, exact cap, cap + 1, too-short file and arithmetic boundaries | Count artifact requests: zero when `S < 8`; prefix only for invalid `N`; exactly the two §3 intervals on success. Validate parity with the local `Report`. No HTTP dependency needed for this gate. |
| R2 · transport | Two loopback origins (Hub and storage), fixed public fixture, redirects and recorded requests. Exercise wrong status/range/size/encoding, truncation, stale revision, over-budget metadata, unexpected origin, timeout and cancellation. | No fallback or read beyond budget, no successful partial output or cache residue; rejected response headers never enter the body-consumption path. Neither origin sees credentials. Logs/errors contain no signed location. |
| R3 · parser resilience | Generate bounded arbitrary and mutated valid headers, retain regression seeds; compare known-good descriptors with fixtures from a documented independent Safetensors writer. Measure peak memory on near-limit inputs. | No panic, wraparound or layout mismatch for supported fixtures. Record header size **and** peak process memory; set/test the supported memory budget before claiming one. |
| R4 · compatibility | Separately authorized, opt-in smoke run on a small public artifact pinned to an OID. Record version, platform, request counts, application bytes and revision; compare remote and local reports for the known fixture. | Reproducible redacted evidence; fail on unexpected over-read or origin. No credentials or live network needed for normal CI. `cargo --offline` alone does not isolate tests from the network. |

## 6. Delivery and release checklist

| Milestone | State | Owner and exit evidence |
| --- | --- | --- |
| M0 · local inspector | Implemented baseline, not released | Formats + interfaces: local parser/CLI tests and demo in §1. |
| M1 · exact reads | Implemented; R1 passed offline at `2dc75ff` | Transport + formats: `cargo test --locked --offline --test ranges` passed all 7 cases. For the 1 KiB header the source observed `0..=7`, `8..=1031`, exactly 1,032 bytes delivered and a report equal to local inspection. No HTTP requests were made. |
| M2 · public remote CLI | Implemented; R2 passed on loopback at `df5ddca` | Transport + interfaces: `cargo test --locked --offline --lib transport::hub`. The pinned 1 KiB fixture matched the local report: 5 GETs (4 ranged), 2 redirects, 122 metadata bytes and 1,032 artifact bytes. An ignored range failed before the client consumed its body. No live Hub, TLS interoperability or release test. |
| M3 · first release candidate | **Next** | Maintainer + independent reviewer: pass R3/R4 and the checklist below at one candidate revision. If a gate fails, keep the build a development version; fix and rerun. |

For each gate, record **revision, owner, command/fixture, expected vs observed result and remaining exclusions** in the change or release record. Update the table when evidence lands, not when a date passes.

- [ ] Build and test from a clean checkout with the committed lockfile on every advertised OS/architecture. Declare the supported Rust version(s) and test them. Today's Linux CI is not a portability guarantee.
- [ ] Review parser limits, redirects, dependency advisories/licenses, cancellation and redaction on the integrated candidate. Resolve blocking findings or narrow the supported scope and retest; do not waive silent misinspection.
- [ ] Install the candidate from a clean local package/build and run the documented local and remote examples. Ensure the README, help and Pages distinguish released capabilities from this roadmap. Confirm the package contains no private fixtures or credentials.
- [ ] Record tag-to-source and artifact checksums, changelog, supported inputs, known limits, and a way to report defects. Document withdrawal of a bad release and how users select the previous known-good version (or stop using the first release). Rehearse locally before distribution.
- [ ] Obtain explicit approval for live checks, tagging, publication and deployment as applicable. [`Cargo.toml`](Cargo.toml) currently has `publish = false`. Passing tests, changing this document, or publishing the field guide does not release the CLI.
