### The Recommendation: Build `hfscope`

The strongest move is a standalone single-binary Rust crate named **`hfscope`** (or **`ckptscope`**): a **zero-download Hugging Face checkpoint inspector, cross-format quantization differ, VRAM/KV-cache fit solver, and `hf.lock` supply-chain CI gate**.

A quick check of GitHub and `crates.io` shows that names like `hflock`, `weightscope`, `tensorscope`, `shardscope`, and `modelguard` already have existing repositories, whereas **`hfscope`** and **`ckptscope`** remain open and pair naturally with **`parqscope`** and **`llmrace`**. More importantly, existing tools leave a clear gap: for example, `tensor-scope` is a Windows-only C#/WPF desktop viewer limited to local `.safetensors` files, `hflock` downloads full weights to mirror YAML lists, and `modelguard` focuses on license text scanning rather than binary tensor verification.

Why this specific project gives you maximum leverage and durability:

* **Model-release tailwinds rather than obsolescence:** Every time Qwen, Llama, DeepSeek, Gemma, Mistral, or multimodal labs release new weights—or enterprises pair frontier Anthropic/OpenAI APIs with open embedding, reranker, and local models—thousands of community `.gguf`, `.safetensors`, FP8, and MLX conversions hit the Hub. Silent conversion bugs (dropped tied-embedding heads, BF16-to-FP16 overflow, mismatched RoPE scaling, vocab/chat-template drift, or corrupted shards) routinely waste 50–200 GB downloads.
* **Forms a cohesive 3-tool Rust ML infrastructure suite:** `parqscope` owns the **dataset/columnar layer**, `hfscope` owns the **model artifact & hardware-fit layer**, and `llmrace` owns the **live inference & statistical evaluation layer**.
* **Direct architectural reuse:** You can carry over your established Rust idioms—`#![forbid(unsafe_code)]`, Ratatui `--tui`, zero-CDN embedded Local Web Studio (`--ui`), cancel-safe stdio MCP server (`src/mcp/`), SARIF 2.1.0 CI exit gates, and strict sub-1,500-LOC module boundaries.

---

## Technical Design Document (TDD): `hfscope`

### 1. Problem Statement, Goals & Non-Goals

#### Goals

1. **Zero-Payload Remote Forensics (`hfscope inspect`):** Inspect any `hf://org/repo[@rev]` or local checkpoint in **roughly 1–3 seconds** (assuming standard broadband RTT) by reading Hub JSON metadata and byte-bounded file headers (`Range: bytes=...`) without downloading tensor payloads.
2. **Cross-Format Structural & Quantization Diff (`hfscope diff`):** Compare a base `.safetensors` repo against a quantized `.gguf`, sharded `.safetensors`, or fine-tuned revision—verifying canonical tensor parity, shape/transposition invariants, dtype coercion risks, tokenizer vocab counts, and `config.json` hyperparameter drift.
3. **Deterministic Hardware & KV-Cache Fit (`hfscope fit`):** Compute exact memory envelopes (mixed per-tensor quantized weight bytes + GQA/MQA/MLA KV-cache + activation overhead) across target context lengths and GPU/Apple Silicon profiles.
4. **Supply-Chain Pinning & CI Gate (`hfscope lock` / `hfscope audit`):** Pin floating Hub revisions (`main`) to immutable Git commit SHAs and LFS/Xet SHA-256 digests in `hf.lock`, while failing CI (with SARIF output) on unsafe pickle opcodes, malformed header bounds, `trust_remote_code` requirements, or restricted licenses.

#### Explicit Non-Goals (YAGNI)

* **No weight-value forward passes or perplexity scoring:** Numeric output benchmarking belongs in `llmrace`; `hfscope` inspects structural, metadata, cryptographic, and byte-layout invariants.
* **No Python runtime or pickle execution:** `.pt` / `.bin` files are inspected exclusively via static byte/ZIP-directory opcode scanning.

---

### 2. System Architecture & Module Layout

To preserve clean Single Responsibility Principle (SRP) boundaries and keep every module well under 1,500 LOC from day one, structure the crate into eight focused subsystems:

```text
hfscope/
├── src/
│   ├── cli/            # Clap argument definitions + subcommand dispatch (inspect, diff, fit, lock, audit, mcp)
│   ├── transport/      # Hub API client, manual-redirect Range fetcher, auth-strip guard, immutable SHA header cache
│   ├── formats/        # ArtifactInspector trait + safetensors, safetensors_index, gguf_v3, config_json, pickle_guard
│   ├── canonical/      # Architecture-aware tensor name mapper (HF transformers <-> GGUF blk.* <-> MLX)
│   ├── analysis/       # Structural diff engine, BF16->FP16 & tied-weight rules, VRAM/KV-cache math, SARIF builder
│   ├── lock/           # Repo scanner + deterministic hf.lock TOML serializer/verifier
│   ├── tui/            # Ratatui interactive layer tree, quantization distribution chart & VRAM slider
│   ├── ui/             # Embedded Axum/tiny-http zero-CDN Local Web Studio (--ui) + SVG badge/card exporter
│   └── mcp/            # Cancel-safe stdio JSON-RPC MCP server exposing inspect/diff/fit/audit tools to coding agents
└── tests/
    ├── fixtures/       # Pure-Rust in-memory synthetic binary builders (Safetensors, GGUF v2/v3, Pickle ZIPs)
    └── wiremock_hub/   # Simulated Hugging Face API + Xet/CDN 302 redirect & HTTP 206 Partial Content tests

```

---

### 3. Wire Protocol, Byte Budgets & Security Mechanics

Inspecting multi-hundred-gigabyte repositories in a couple of seconds relies on exact byte-range mechanics across Hugging Face's Git/LFS/Xet backend. Network payload sizes and latencies below represent typical observed ranges and vary with shard count, vocabulary size, and network round-trip latency.

| Target Artifact | Network Requests Issued | Typical Bytes Transferred | What `hfscope` Extracts |
| --- | --- | --- | --- |
| **Repo Metadata** (`/api/models/{id}?blobs=true`) | `1 GET` | 5 KiB – 80 KiB | Resolved `sha`, `gated`, `cardData.license`, `hashAlgorithm` (SHA-1/SHA-256), `siblings[]` sizes & LFS/Xet digests |
| **Single `.safetensors`** | `1–2 Range GETs` | 16 KiB – 250 KiB | 8-byte `u64` LE header length `N` + `N`-byte UTF-8 JSON tensor map (`dtype`, `shape`, `data_offsets`, `__metadata__`) |
| **Sharded `.safetensors` (e.g., 30 shards)** | `1 GET` (index) + bounded parallel `Range GETs` (max 8 in flight) | 150 KiB – 2.5 MiB | `model.safetensors.index.json` weight map + per-shard offset/hole verification against declared `X-Linked-Size` |
| **Single or Sharded `.gguf` (v2 / v3)** | `1–3 adaptive Range GETs` | 512 KiB – 6 MiB | `0x47475546` magic, endianness, KV metadata (including full `tokenizer.ggml.*` arrays), and `tensor_info` descriptors |

#### Critical Transport Edge Cases to Handle Properly

1. **Manual Redirect Handling & Token Leak Prevention:** Calling `[https://huggingface.co/](https://huggingface.co/){id}/resolve/{sha}/{path}` returns an HTTP `302`/`307` redirect to external storage (CloudFront, S3, or `cas-bridge.xethub.hf.co`) while attaching Hub headers (`X-Repo-Commit`, `X-Linked-ETag`, `X-Linked-Size`) on the redirect response itself. `reqwest` must run with `redirect::Policy::none()` on step 1 so `hfscope` captures those headers, validates `X-Repo-Commit` and `X-Linked-ETag` against unsafe characters, and **strips the `Authorization: Bearer hf_...` header** before issuing the `Range: bytes=...` request to the signed presigned CDN/Xet URL (forwarding `Authorization` to S3 presigned URLs causes `400 InvalidArgument` failures and risks token leakage).
2. **Coalesced Speculative Range Reads:** Instead of reading 8 bytes for a `.safetensors` length prefix and paying a second TLS round-trip for the JSON header, request `Range: bytes=0-65535` (64 KiB) up front. For most single-file models, the entire header arrives in **one round-trip**; if `N + 8` exceeds 64 KiB (and is under the 100 MB DoS ceiling), fetch only the remaining tail `Range: bytes=65536-{N + 7}`.
3. **Streaming GGUF v3 Cursor:** Unlike Safetensors, GGUF headers do not declare their total header byte length at byte 0; the `tokenizer.ggml.tokens` string array sits inside the KV section before `tensor_info` and typically spans 1.5–4 MiB on 128k–256k vocab models. Use a buffered `AsyncRangeCursor` that pulls an initial 2 MiB window (`bytes=0-2097151`) and fetches sequential 2 MiB chunks on demand until `tensor_count` descriptors are parsed, then stops immediately before `tensor_data[]`.
4. **Immutable Content-Addressed Header Cache:** Once `main` is resolved to an immutable commit `sha`, cache parsed `ArtifactManifest` blobs under `~/.cache/hfscope/v1/{sha}/{filename}.bin`. Repeated diffs or `hfscope fit` explorations become instantaneous (sub-5ms offline).

---

### 4. Core Rust Domain Contracts

All core parsing and analysis operates on pure, transport-agnostic Rust types with `#![forbid(unsafe_code)]`:

```rust
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoRevision {
    pub namespace: String,
    pub name: String,
    pub kind: RepoKind,          // Model | Dataset
    pub requested_rev: String,   // e.g., "main" or tag
    pub resolved_sha: String,    // Immutable 40-char SHA-1 or 64-char SHA-256 commit OID
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageDtype {
    F32, F16, BF16, FP8E4M3, FP8E5M2, I32, I16, I8, U8,
    // Block-quantized GGML / MLX types (block_elements, block_bytes)
    Q4_0, Q4_K, Q5_K, Q6_K, Q8_0, IQ2_XXS, IQ3_XS, MXFP4,
}

impl StorageDtype {
    /// Exact byte size validation for contiguous or block-quantized tensors.
    pub fn expected_bytes(self, num_elements: u64) -> Result<u64, LayoutError> {
        let (block_elems, block_bytes): (u64, u64) = match self {
            Self::F32 | Self::I32 => (1, 4),
            Self::F16 | Self::BF16 | Self::I16 => (1, 2),
            Self::FP8E4M3 | Self::FP8E5M2 | Self::I8 | Self::U8 => (1, 1),
            Self::Q4_0 => (32, 18),
            Self::Q8_0 => (32, 34),
            Self::Q4_K => (256, 144),
            Self::Q5_K => (256, 176),
            Self::Q6_K => (256, 210),
            Self::IQ2_XXS => (256, 66),
            Self::IQ3_XS => (256, 110),
            Self::MXFP4 => (32, 17),
        };
        if num_elements % block_elems != 0 {
            return Err(LayoutError::MisalignedQuantBlock { num_elements, block_elems });
        }
        (num_elements / block_elems)
            .checked_mul(block_bytes)
            .ok_or(LayoutError::ByteCountOverflow)
    }
}

#[derive(Debug, Clone)]
pub struct TensorDescriptor {
    pub raw_name: String,
    pub canonical_name: String,  // Normalized (e.g., "layers.0.attn.q_proj.weight")
    pub dtype: StorageDtype,
    pub shape: Vec<u64>,
    pub byte_range: (u64, u64),  // Half-open [start, end) relative to payload start
    pub shard_file: String,
}

#[derive(Debug, Clone)]
pub struct ModelArtifactManifest {
    pub repo: Option<RepoRevision>,
    pub format: ArtifactFormat,  // Safetensors | ShardedSafetensors | GgufV2 | GgufV3
    pub architecture: Option<String>,
    pub hyperparams: ModelHyperparams,
    pub tensors: BTreeMap<String, TensorDescriptor>, // Keyed by canonical_name
    pub raw_metadata: BTreeMap<String, String>,
}

```

#### High-Signal Structural Audit Rules (`src/analysis/`)

These deterministic checks catch real-world bugs that cause silent quality collapse or runtime crashes:

1. **`SAF-001` Offset Bounds, Overlap & Hole Check:** Sorts all `[start, end)` `data_offsets` in every `.safetensors` shard, confirming `start == prev_end` (no unindexed padding holes or overlapping intervals), `shape.product() * dtype == end - start`, and `header_bytes + max_end == declared_file_size` (catching truncated uploads before download).
2. **`DIFF-002` Orphaned Tied-Embedding Head:** Detects when a converter strips `lm_head.weight` (or `output.weight` in GGUF) assuming tied embeddings while `config.json` has `tie_word_embeddings: false` (or vice versa), which otherwise initializes the output projection randomly at load time.
3. **`DIFF-003` Lossy BF16-to-FP16 Exponent Clipping Warning:** Flags checkpoints converted directly from `BF16` (8 exponent bits) to `FP16` (5 exponent bits), warning of potential `Inf`/`NaN` overflow in high-norm residual/attention layers.
4. **`DIFF-004` Tokenizer & RoPE Metadata Drift:** Compares `vocab_size` against `embed_tokens.weight.shape[0]`, verifies `rope_theta` / `rope_scaling` parity between `config.json` and GGUF `*.rope.freq_base`, and hashes normalized `chat_template` strings so silent prompt-format regressions stand out immediately.
5. **`SEC-001` Zero-Exec Pickle & Remote Code Gate:** Flags `.bin`/`.pt` weights containing `GLOBAL`/`REDUCE`/` persistent_load` opcodes or repositories requiring `auto_map` (`trust_remote_code=True`), emitting SARIF 2.1.0 findings with nonzero CI exit codes.

#### Hardware & KV-Cache Envelope Math (`hfscope fit`)

For a given sequence length $L$, batch size $B$, layer count $N_{\text{layers}}$, KV head count $H_{kv}$, head dimension $D_h$, and KV cache precision $b_{kv}$ bytes per element (or latent dimension $D_{\text{latent}} + D_{\text{rope}}$ for DeepSeek-style MLA architectures):

$$\text{Bytes}_{\text{total}} = \sum_{t \in \text{Tensors}} \text{Bytes}(t) + B \cdot L \cdot N_{\text{layers}} \cdot \text{Bytes}_{\text{KV/token}} + \text{Bytes}_{\text{activation\_scratch}} + \text{Bytes}_{\text{runtime\_context}}$$

Because `hfscope` sums **actual per-tensor storage types** from the parsed header rather than multiplying total parameters by a rough "4.5 bits/weight" guess, it accurately models mixed-precision quantizations (such as Unsloth/Bartowski dynamic quants where sensitive attention/MoE router layers remain in `Q8_0`/`BF16` while FFN experts use `IQ3_XS`/`Q4_K`).

---

### 5. Test-Driven Development (TDD) Verification Plan

Write the test harness **before** wiring live Hub networking so every binary parser and security invariant is deterministic, offline, and fuzz-hardened.

#### Layer 1: Red-Green Unit Tests with Synthetic Byte Builders (Zero Network)

Create `tests/fixtures/builders.rs` with two helper builders—`SyntheticSafetensorsBuilder` and `SyntheticGgufV3Builder`—that emit raw `Vec<u8>` buffers in memory. Write these failing tests first:

1. **Valid minimal Safetensors & GGUF v3 headers:** Verify `RangeCursor` parses a 3-tensor model using fewer than 4 KiB read from a simulated 10 GiB virtual stream (assert `mock_stream.bytes_read() <= 4096`).
2. **DoS Allocation Bomb (`SAF-DOS-01`):** Craft an 8-byte header prefix claiming `N = 500_000_000` (500 MB) and a tensor with shape `[u64::MAX / 2, 4]`. Assert immediate `Err(HeaderTooLarge)` and `Err(ByteCountOverflow)` with zero heap allocation panics.
3. **Overlapping & Truncated Offsets (`SAF-001`):** Craft two tensors with `data_offsets: [0, 1024]` and `[512, 1536]`, plus a shard whose `X-Linked-Size` is 16 bytes shorter than `8 + N + max_offset`. Assert exact diagnostic codes.
4. **Big-Endian vs. Little-Endian GGUF v3:** GGUF v3 supports big-endian files without an explicit endianness flag byte (inferred by checking whether the `version` `u32` reads as `3` or `0x03000000`). Test both byte orders explicitly.
5. **Cross-Format Name Canonicalization:** Build a synthetic Llama/Qwen Safetensors manifest and an equivalent GGUF v3 manifest; assert `hfscope diff` reports zero missing tensors, then drop `output.weight` while setting `tie_word_embeddings = false` and assert `DIFF-002` fires.

#### Layer 2: Property-Based Fuzzing (`proptest`)

* Feed arbitrary byte slices and randomly mutated valid Safetensors/GGUF headers into `parse_safetensors_header` and `parse_gguf_header`.
* **Invariant:** No input slice may cause a panic, out-of-bounds slice index, integer overflow, or memory allocation exceeding `--max-header-bytes` (default 64 MiB).

#### Layer 3: `wiremock` Transport & Security Contract Tests

* Spin up two local `wiremock` servers in `cargo test`: `hub_mock` (`127.0.0.1:ephemeral_1`) and `xet_cdn_mock` (`127.0.0.1:ephemeral_2`).
* Have `hub_mock` return `302 Found` with `Location: http://xet_cdn_mock/blob`, `X-Repo-Commit: a1b2c3...`, and `X-Linked-Size: 14500000000`.
* **Security assertion:** Configure `xet_cdn_mock` to **fail the test immediately** if an `Authorization` header is present on the redirected `Range` request, proving `HF_TOKEN` cannot leak across origins.
* **Header-injection assertion:** Have `hub_mock` return `X-Repo-Commit: ../../etc/passwd` and assert `hfscope` rejects the response before touching the local cache.

#### Layer 4: Gated Live Smoke Suite (`cargo test -- --ignored live_hub`)

* Run nightly in GitHub Actions against tiny, stable public repos (e.g., `hf-internal-testing/tiny-random-LlamaForCausalLM` and a small public GGUF repo) asserting total bytes transferred remain below 5 MiB.

---

### 6. Six-Week Delivery & Traction Roadmap

* Week 1: Core Transport & Safetensors Forensics
Implement `RangeCursor`, manual-redirect Xet/CDN transport with token-strip security tests, immutable SHA cache, and single/sharded `.safetensors` inspection (`hfscope inspect`). Hit 100% green on `wiremock` and `proptest` fuzz suites.


* Week 2: Streaming GGUF v2/v3 Parser & Canonical Mapper
Add the chunked GGUF v2/v3 metadata and tensor-info state machine (supporting both little- and big-endian v3 headers) plus canonical tensor mapping across Llama, Qwen, DeepSeek, Gemma, and Mistral architectures.


* Week 3: Cross-Format Diff & Hardware/KV-Cache Fit Engine
Ship `hfscope diff` (catching tied-head drops, BF16-to-FP16 risks, RoPE/vocab/chat-template drift) and `hfscope fit` with Apple Silicon M1–M4 and NVIDIA consumer/datacenter profiles.


* Week 4: hf.lock Pinning, Pickle Guard & SARIF CI Gate
Add static pickle/ZIP opcode detection, `hfscope lock` (writing deterministic TOML lockfiles with commit OIDs and SHA-256 digests), SARIF 2.1.0 output, and a reusable GitHub Action (`dfbustosus/hfscope-action`).


* Week 5: Ratatui TUI, Local Web Studio (--ui) & MCP Server
Port your `--tui`, zero-CDN `--ui` Local Web Studio (with interactive context-length VRAM sliders and shareable SVG model-audit cards), and cancel-safe stdio MCP server so Claude Code and Cursor can audit Hub models pre-download.


* Week 6: Empirical Hub Audit Study & Public Launch
Publish v0.1.0 on `crates.io` (`cargo install hfscope`), deploy a zero-GPU Docker Hugging Face Space demo, and launch on Hacker News, `r/LocalLLaMA`, `r/rust`, and `dev.to` with a data-backed post auditing hundreds of popular Hub quantizations in under two minutes without downloading weights.


### Why Week 6 Drives Outsized Traction

Engineering posts backed by surprising empirical findings travel far further than generic "Announcing my CLI" posts. Running `hfscope` across 500 popular community conversions on Hugging Face and publishing concrete measurements—how many have mismatched `vocab_size` / `chat_template` configs, unpinned base revisions, or missing tied-weight flags, alongside clean SVG cards generated directly by `hfscope --ui`—gives developers an immediate reason to star the repo and run `cargo install hfscope` on their own checkpoints.

Would you like me to scaffold the initial **`Cargo.toml` dependencies, `RangeCursor` async trait, and the Week 1 `wiremock` + `SyntheticSafetensorsBuilder` test file** so you can initialize the repository right away?