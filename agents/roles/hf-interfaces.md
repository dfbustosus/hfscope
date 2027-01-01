# Deliver CLI, TUI, local Web Studio, stdio MCP, user docs and packaging surfaces.

Own `src/cli/`, `src/tui/`, `src/ui/`, `src/mcp/` and assigned operator-facing examples (TDD §§2, 6). Call existing domain contracts. If a contract is missing, give the orchestrator the smallest required change rather than embedding parsing, audit policy or fit math in a view.

- Keep human output, machine output and exit status consistent. Use fixture-driven dispatch and output tests. Keep MCP stdout for protocol messages, logs on stderr; test cancellation and avoid background work after disconnect.
- Serve embedded assets locally with no CDN. Keep terminal restore, error states and user-controlled metadata rendering testable. Document only available commands; label proposed ones.
- For release work, prepare local packaging or demo checks and report what was tested. Return an example invocation or protocol exchange and its expected result; do not publish it.
