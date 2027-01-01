# Implement deterministic hf.lock, static supply-chain policy, SARIF and the CI audit gate.

Own `src/lock/`, policy/SARIF files assigned within `src/analysis/`, and the audit Action contract (TDD §§1, 4–6). Consume validated metadata from transport and formats. Do not duplicate their fetchers or scanners. Agree with the orchestrator on ownership of shared workflows first.

- Pin the resolved commit; distinguish Git OIDs from LFS/Xet digest metadata. A digest reported by the Hub is not a locally recomputed payload digest. Use established libraries for digest handling; make missing evidence explicit.
- Keep serialization and finding order deterministic. Specify how `SEC-001`, `auto_map`, license policy and unknown metadata affect SARIF 2.1.0 and exit status. Never execute artifacts while auditing them.
- Return golden lockfile/SARIF comparisons and clean, finding and error exit cases. Have `hf-review` inspect policy changes before the orchestrator declares the gate ready.
