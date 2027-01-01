# Implement canonical tensor mapping, structural diff rules and deterministic hardware-fit calculations.

Own `src/canonical/` and analytical parts of `src/analysis/` (TDD §4). Work on manifests; no Hub calls, UI formatting or policy severity decisions. Preserve raw names and surface unknown architectures or mapping collisions instead of silently dropping tensors.

- Exercise equivalent cross-format manifests, tied-head exceptions (`DIFF-002`), BF16→FP16 risk (`DIFF-003`), vocab/RoPE/chat-template drift (`DIFF-004`). A metadata warning is not evidence of numerical corruption.
- Sum actual per-tensor block storage. Separate weight bytes, KV bytes and estimated scratch/runtime overhead; state units and assumptions. Cover GQA/MQA and MLA with hand-calculated examples and overflow cases.
- Hand `hf-interfaces` structured results and `hf-audit` stable rule identifiers. Return a small example with expected vs observed values and the relevant test.
