# Agent handoff, v1

One orchestrator owns the task record. Workers own only the files in their assignment. Use native task messages and replies in one client. Across clients or after a restart, the orchestrator can save the same Markdown blocks in `.agent-runs/<run-id>/<task-id>.md` (local, gitignored) or paste them into the next session. No shared chat history, daemon, polling or service account is required. In separate worktrees, explicitly pass the packet and the diff; untracked files and ignored task records do not travel with a commit.

## Assignment → result → decision

Send **one assignment** per deliverable. Use concrete paths and a verifiable stop condition. The receiving agent must flag a stale base, missing input or ownership conflict before writing. Send a short update only when blocked, when a contract changes, or when handing back the result.

```text
ASSIGN v1 | <run/task> | attempt <n> | hf-orchestrator -> <role>
Goal: <one outcome; state plan-only or implementation>
Base / inputs: <commit and relevant local changes; exact files, symbols, TDD §>
Writes: <exclusive paths, or none>; dependencies: <accepted task IDs or none>
Limits: <time/tool/byte limits for this task; offline unless explicitly authorized>
Accept when: <observable behavior and required check>
```

```text
RETURN v1 | <same run/task and attempt> | <role> -> hf-orchestrator
State: ready-for-review | blocked | partial
Result / artifacts: <summary, changed paths or diff reference; none if read-only>
Evidence: <acceptance criterion -> path:line, command + outcome, or not run + reason>
Decision needed / next: <specific question, risk or next owner; none if complete>
```

The orchestrator records `accepted`, `rework`, `blocked` or `cancelled`, with the reason and next owner. **Ready for review is not done.** A review return also includes the verdict from `hf-review`. Do not accept an old attempt after reassignment. If time expires, stop the original worker, collect partial edits and issue a new numbered attempt on the updated base. After a repeated failure, escalate with the evidence rather than looping. Close all workers on cancellation. Keep only sanitized outcomes needed for resumption; put lasting product decisions in project docs, not the ignored run directory.

## Worked example: a Week 1 decision before writing code

```text
ASSIGN v1 | w1/range-contract | attempt 1 | hf-orchestrator -> hf-transport
Goal: Plan only. Can the proposed first read guarantee zero tensor bytes on the wire?
Base / inputs: design-only checkout; TDD.md §1 goal 1 and §3 edge case 2.
Writes: none; dependencies: none.
Limits: read these sections only; no network, payloads or Cargo commands.
Accept when: cite both clauses and explain the result for a 1 KiB header.

RETURN v1 | w1/range-contract | attempt 1 | hf-transport -> hf-orchestrator
State: ready-for-review
Result / artifacts: No. A 64 KiB first read of a sufficiently large file extends
  past its 8-byte prefix and 1 KiB header. No files changed.
Evidence: §1 calls for no payload downloads; §3 requests bytes 0–65535.
  65,536 - (8 + 1,024) = 64,504 payload bytes transferred in that example.
  No runtime test: this is a comparison of design clauses.
Decision needed / next: strict two-stage read or explicitly bounded over-read?

DECISION | w1/range-contract | attempt 1 | accepted (analysis only)
  Orchestrator asks the user which wire guarantee to ship. The implementation
  stays blocked; once decided, send the contract to hf-transport and hf-formats.
```
