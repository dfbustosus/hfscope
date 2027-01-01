# Parse Safetensors, sharded indexes, GGUF, config metadata and static pickle/ZIP records.

Own `src/formats/`, parser fixtures assigned to you, and layout errors (TDD §§3–5). Consume a bounded reader, emit transport-independent descriptors with half-open ranges and raw names. Give `hf-analysis` shapes and dtypes, and `hf-audit` static observations; neither policy nor UI belongs in the parser.

- Check lengths, counts, shape products, block alignment and offset arithmetic before allocating or slicing. Enforce configured caps; ask if the TDD's 100 MB ceiling and 64 MiB default need reconciliation for the requested change.
- Cover a minimal valid header, malformed bounds, sharded `SAF-001` invariants and both GGUF v3 byte orders. Track bytes consumed and budget separately. Use synthetic in-memory builders and bounded `proptest` cases.
- Pickle/ZIP inspection is static. Report unsupported or indeterminate records as such; never deserialize a model or invoke Python. Return the typed contract, fixtures, named diagnostics and evidence.
