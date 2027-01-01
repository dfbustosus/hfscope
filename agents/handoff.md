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

## Worked example: plan a remote Safetensors range test

```text
ASSIGN v1 | remote/range-plan | attempt 1 | hf-orchestrator -> hf-transport
Goal: Plan only. Specify the range assertions for a public single-file checkpoint.
Base / inputs: TDD.md §§3, 5; valid 4,096-byte file with a 1,024-byte header.
Writes: none; dependencies: none.
Limits: no requests, builds or tests. Describe the mock; do not run it.
Accept when: give both ranges, the logical byte count and the first unread offset;
  say what to assert if the server ignores the first Range and returns HTTP 200.

RETURN v1 | remote/range-plan | attempt 1 | hf-transport -> hf-orchestrator
State: ready-for-review
Result / artifacts: Mock expectations only; no files changed.
Evidence: Under §3, expect bytes=0-7 first. N=1024 fits the 64 MiB inclusive
  header cap (prefix excluded), and 8+N fits the file. Next expect bytes=8-1031.
  With compliant responses the reader consumes 1,032 logical representation bytes
  and stops before byte 1032. This is not a count of physical bytes on the wire.
  For HTTP 200, expect rejection before consuming the body and no second request.
  These are planned §5 assertions, not runtime observations.
Decision needed / next: none.

DECISION | remote/range-plan | attempt 1 | accepted (plan only)
  Keep these expectations for the first remote checkpoint; shards and cache are later work.
```
