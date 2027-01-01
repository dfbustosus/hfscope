# hfscope CLI reference

`inspect` reports the validated layout of **one Safetensors file**. For the source checkout, build and a sample report, see [Try the two-tensor demo](../README.md#try-the-two-tensor-demo).

## Invocation

```text
hfscope inspect --demo
hfscope inspect <local-path>
hfscope inspect -- <literal-local-path>
hfscope inspect hf://OWNER/REPO/path/to/file.safetensors
hfscope inspect hf://OWNER/REPO@REV/path/to/file.safetensors
hfscope inspect --help
```

From the checkout, use `cargo run --locked --` in place of `hfscope`. Top-level help and `inspect` help both accept `-h` or `--help`. `--demo` uses a bundled synthetic file. Local inspection requires a regular file; use the `--` **after** `inspect` for a local path beginning with `-` or `hf://`.

Only lowercase `hf://` selects Hub inspection. The two Hub forms above are templates, not example repositories:

- Replace `OWNER` and `REPO` with a public model repository’s owner and name. Omit `@REV` for `main`, or supply a branch, tag or full commit ID.
- Supply a relative path ending in lowercase `.safetensors`. Nested directories are allowed; the revision must be a single component.
- The descriptor is at most 4,096 bytes. Each component (owner, repo, revision or path segment) is 1–255 bytes and may contain only ASCII letters, digits, `.`, `_` or `-`. Neither `.` nor `..` is a valid component. No credentials, query, fragment, percent escapes or custom origin.

**Capability boundary:** Hub reads are anonymous. There is no token lookup, private or gated access, cookie handling, proxy or cache. Shard indexes and GGUF are not supported. Diff, fit, lock, audit and interactive interfaces are [design goals](../TDD.md), not commands.

## Reading a report

The table is sorted by tensor **name**, not by position. Each range is `[start, end)` in bytes relative to the payload start. Add `8 + N` to either offset for its position in the file, where `N` is the header length. To pass validation, each span must match the size implied by its shape and dtype, and the spans must cover the payload without gaps or overlaps.

| Report field | Meaning on success |
| --- | --- |
| JSON header bytes | `N`, including JSON padding but excluding the 8-byte prefix. |
| Metadata bytes read (local/demo) | Bytes read from the file for the prefix and header: `8 + N`. |
| Payload bytes described | File length minus `8 + N`. This is the length accounted for by the tensor spans, not a transfer count. |
| Payload bytes read | Bytes read by the inspector beyond the header: `0`. No tensor values or payload digest have been verified. |

The shared format limits are **64 MiB of header** (inclusive, prefix excluded), **100,000 tensors**, **64 dimensions per tensor** and **16,384 metadata pairs**. The header limit is not a total memory bound. Unsupported dtypes are rejected rather than assigned a guessed width.

## Hub requests and counters

One metadata GET resolves the revision to an immutable commit (40 or 64 hexadecimal digits) and obtains the selected file’s byte size. The metadata must match the repository, and there must be exactly one sibling with the requested path and its own integer `size`; `lfs.size` alone does not suffice. Both artifact GETs start at that commit. The first requests `bytes=0-7`; the second requests `bytes=8-(7+N)` only if `N` is nonzero and fits the header limit and file. HTTP range endpoints are inclusive: for `N = 1024`, the last requested byte is 1031.

| Hub report field | What to count |
| --- | --- |
| Hub metadata JSON body bytes read | Bytes read from the revision API response. These are not bytes of the Safetensors file. |
| Artifact bytes read (prefix + header) | Bytes delivered by the range reads: `8 + N` on success, at most 8 bytes + 64 MiB. The JSON header count is already included. |
| HTTP GETs (including redirect hops) | All GETs across origins. |
| GETs with Range (including redirect hops) | The subset of GETs carrying `Range`, including requests reissued after an artifact redirect. |
| Redirect hops followed | Redirects actually followed. Do not add these to total GETs. |

Without redirects a successful inspection uses **3 GETs, 2 with Range, 0 hops**. Byte counts measure application reads, **not physical network traffic**. They exclude HTTP heads, redirect bodies, TLS overhead and socket read-ahead. For a valid file neither range includes payload; a peer can still send unsolicited bytes.

## When a Hub read is refused

| Constraint | Policy |
| --- | --- |
| Budget | 30 seconds for the whole inspection, including redirects and body reads. Late results are rejected; synchronous parsing is not preempted. At most five redirect hops per logical GET. No full-download fallback. |
| Origins and identity | Metadata redirects must stay on the HTTPS Hub origin. Artifact redirects may also go to `cas-bridge.xethub.hf.co`, `cdn-lfs.hf.co` or `cdn-lfs-us-1.hf.co` over HTTPS. Conflicting commit, size or validator claims stop inspection. |
| Metadata framing | Each HTTP response head is limited to 64 KiB. A metadata `200` body may be at most 4 MiB with `Content-Length`, or **strictly less** than 4 MiB when delimited by connection close. |
| Artifact framing | Both final artifact responses must be `206` with a single exact `Content-Range`, including the resolved file size, and matching `Content-Length`. If a range request returns `200`, the client stops without consuming the body. |
| Unsupported responses | The HTTP/1.x client rejects informational responses, non-identity content encodings, declared trailers and multipart responses. Chunked transfer is accepted only on an HTTP/1.1 redirect without `Content-Length`; its body is not consumed. |

## Diagnostics and exit status

On inspection failure the CLI writes a diagnostic to stderr and no tensor table to stdout. Hub diagnostics use fixed messages, not request targets, signed queries or response bodies.

| Hub diagnostic | What to do |
| --- | --- |
| Anonymous access denied (HTTP `401` or `403`) | Choose a file that can be read without signing in. The CLI does not accept tokens. |
| Resource not found (`404`) | Check the owner, repository and `@REV`, then confirm the exact file path at that revision. Omitting `@REV` selects `main`. |
| Rate limit reached (`429`) | Wait before retrying; reduce the frequency of repeated inspections. |
| “server ignored the byte range; full download refused” (`200` on an artifact range request) | Use `hfscope inspect -- <local-path>` if you already have the file. Remote inspection requires `206`; a `200` on the metadata request is normal. |
| Inspection timed out | Retry when the connection is stable. The 30-second budget covers the whole inspection. |
| Invalid Hub response or remote Safetensors file | Check the [response requirements](#when-a-hub-read-is-refused). If you have a local copy, inspect it for a format diagnostic. |
| Hub inspection failed | Check connectivity to the Hub and retry. This generic message does not identify a specific HTTP status. |

| Exit | Meaning |
| --- | --- |
| `0` | Inspection succeeded or help was printed. A closed stdout pipe is also treated as success. |
| `1` | Input, network, validation or output failure. For example, a local `SAF-001` layout error can mean the last declared tensor ends beyond the actual file. |
| `2` | Invalid arguments. A malformed `hf://` descriptor is rejected before any network request. |
