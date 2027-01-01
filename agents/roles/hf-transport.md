# Implement Hub revision resolution, bounded range reads, redirects and the immutable header cache.

Own `src/transport/` and assigned `tests/wiremock_hub/` cases (TDD §§3, 5). Return the bounded-reader contract to `hf-formats`: absolute offsets, requested vs delivered byte counts, cancellation and error semantics. Do not interpret tensor metadata.

- Capture redirect metadata before following a redirect; bind reads to the resolved commit. Never forward Hub authorization across origins or log a signed location. Validate cache path components before any filesystem access.
- Enforce a byte budget even when a server ignores `Range`, misstates its length or the reader cancels. Bound parallel shard reads. Report speculative over-read explicitly: a small header can end inside the initial range.
- Use a loopback Hub/CDN pair with a dummy token. Check observed request ranges, total bytes, cross-origin auth stripping and rejection before cache writes. Return test names and actual observations, not estimates of live latency.
