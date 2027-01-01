# Running the hfscope agent team

Start in the repository root with `TDD.md` available. All four clients use the same [project instructions](../AGENTS.md), [role cards](roles/) and [handoff](handoff.md). The native definitions are already in the tree; Python is only for maintaining them.

| Client | Start the orchestrator | How it delegates |
| --- | --- | --- |
| OpenCode | Quit and restart `opencode`. The project default is `hf-orchestrator`. | `opencode agent list` should show one `hf-` primary and six subagents. The primary's Task tool is scoped to those six. |
| Claude Code | `claude --agent hf-orchestrator` | The main thread uses its Agent allowlist from `.claude/agents/`. `CLAUDE.md` imports the shared instructions. Start the orchestrator as the main agent. |
| Codex | Start `codex` in the project; ask **“Act as hf-orchestrator and use the project subagents.”** | The main thread coordinates via `AGENTS.md`; six specialist definitions live in `.codex/agents/`. Project-local config requires a trusted checkout and subagents enabled in the client. |
| Antigravity | Open the repository folder as the workspace. In a client with custom agents, select `hf-orchestrator` as the main agent, or use `agy --sandbox --agent hf-orchestrator`. | The main agent invokes specialists from `.agents/agents/`. Check **Project Settings → Customizations → Custom Agents** or the CLI's `/agents` panel. Restricted workspaces may omit repository agents. |

Only trust a checkout after inspecting its configuration. If your version or organization doesn't enable custom agents, open a session, give it the relevant card from `agents/roles/` and one `ASSIGN v1` packet, then copy its `RETURN v1` back to the coordinator. A single session can also work sequentially; label a self-check as such rather than calling it independent review. No global installation or model pin is required.

**First prompt** (a read-only exercise against the remote inspection contract):

> As hf-orchestrator, plan only for the first remote checkpoint: one public Safetensors file, no shards or cache. Use two read-only `ASSIGN v1` packets. Ask hf-transport for the expected ranges, logical bytes consumed and first unread offset for a valid 4,096-byte file with N=1024, plus what happens if the server ignores Range. Ask hf-formats which length and file-size checks must pass before requesting the header, including the case N=64 MiB. Compare the two returns against TDD §§3–5. No writes, requests or test runs.

## Why seven roles?

There are five distinct implementation outputs. The orchestrator settles contracts between them; a reviewer checks the integrated result without owning the implementation. These are available roles, not seven running sessions. Usually one author is enough. Two workers are useful when the inputs are agreed and the files are disjoint.

| Use this role | For this output | Give its result to |
| --- | --- | --- |
| [hf-orchestrator](roles/hf-orchestrator.md) | Scope, decisions, assignments, integration, release readiness | User or next owner |
| [hf-transport](roles/hf-transport.md) | Bounded remote reads and commit resolution; later, cache | Formats and audit |
| [hf-formats](roles/hf-formats.md) | Validated headers, shard layout and static records | Analysis and audit |
| [hf-analysis](roles/hf-analysis.md) | Canonical names, diff diagnostics and fit envelopes | Interfaces and audit |
| [hf-audit](roles/hf-audit.md) | Deterministic lockfiles, security findings, SARIF and CI status | Interfaces and review |
| [hf-interfaces](roles/hf-interfaces.md) | CLI, TUI, local web, MCP, docs and packaging | Review and orchestrator |
| [hf-review](roles/hf-review.md) | Findings with evidence; gaps distinguished from passing checks | Orchestrator, then responsible author |

Unit tests belong with the feature author. The review role checks across those boundaries. Add a role only when a recurring deliverable needs different ownership, tools or independent judgment; a new subcommand alone doesn't require another agent.

## Tools and access

| Role | Intended capabilities | Boundary |
| --- | --- | --- |
| Orchestrator | Inspect the tree, dispatch and collect tasks, edit integration files, run checks | Only role that delegates. Owns shared files and acceptance; ask before external actions. |
| Five domain authors | Read/search, edit assigned files, local shell for build/test | No worker fan-out. File ownership and per-task budgets are packet rules, not OS access control. |
| Reviewer | Inspect source or supplied excerpts/diffs and return findings | No edits or shell. Supply the actual diff, relevant TDD clauses, and test evidence if the client cannot read files without shell access. |

Tool catalogs differ. OpenCode uses per-role permission maps; Claude and Antigravity use tool lists. Codex inherits the parent sandbox/approvals; the reviewer also disables its shell tool. A prompt is not a sandbox. Where enforced read-only isolation is needed, run the review in a separate read-only session (e.g., `codex --sandbox read-only`) with no write-capable connectors. Keep API credentials, model selection and optional integrations under operator control.

## Maintaining and checking the setup

1. Edit a Markdown file under `agents/roles/`. Its first `#` heading is its routing description; its body is the role prompt. Shared rules go in `AGENTS.md`, packet changes in `agents/handoff.md`, native tool mappings in `scripts/sync_agents.py`.
2. Run `python3 scripts/sync_agents.py`, then `python3 scripts/sync_agents.py --check`. The latter exits nonzero on a missing, stale or obsolete generated file and makes no edits. Include the generated files when sharing changes. When adding a role, update the orchestrator routing and the table above; review its privileges explicitly.
3. For a client upgrade, check discovery and run the first prompt. Inspect both child sessions for scoped `RETURN v1` plans and an unchanged tree. The transport return should match the [worked example](handoff.md#worked-example-plan-a-remote-safetensors-range-test); the formats return should allow N=64 MiB at the cap (prefix excluded) only if the prefix and header fit the file, and reject larger N before the second request. Test rework by giving a worker an obsolete base: it should stop before writing.

Upstream formats: [OpenCode agents](https://opencode.ai/docs/agents/), [Claude Code subagents](https://code.claude.com/docs/en/sub-agents), [Codex custom agents](https://developers.openai.com/codex/subagents), [Antigravity custom agents](https://antigravity.google/docs/subagents/).
