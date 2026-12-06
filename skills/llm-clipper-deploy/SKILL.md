---
name: llm-clipper-deploy
description: Post-build deploy, MCP hot-refresh, and daemon readiness verification for Visual Cue (llm-clipper) after verified compilation and tests in the repository root.
---

# Visual Cue Post-Build Deploy & Hot-Refresh

Use this skill immediately after verifying frontend and Rust release builds/tests pass in the repository root so updated binaries, UI assets, and skills go live without asking the user to run shell commands manually.

## Preconditions

- Confirm `dist/app.html`, `target/release/clipper-mcp.exe`, and `target/release/clipper-daemon.exe` exist from a verified build in the repository root (or pass `-Build` when running the deploy script).

## Deploy Command

Run via shell (`run_command`) from the repository root:

```powershell
powershell -ExecutionPolicy Bypass -File ".\scripts\deploy_and_refresh.ps1"
```

Pass `-Build` only when you want the script itself to run `npm ci`, `npm run build`, and `cargo build --release --locked` before installing.

## What `deploy_and_refresh.ps1` Automates

1. Runs `scripts/install_plugin.ps1 -SkipBuild` (stops `clipper-daemon`, hot-renames locked `clipper-mcp.exe`, copies binaries/FFmpeg/UI/skills/rules/manifests cleanly, resolves `mcp_config.json`).
2. Verifies SHA256 hashes match between the repository build artifacts and `%USERPROFILE%\.gemini\config\plugins\llm-clipper`.
3. Calls Antigravity `RefreshMcpServers` for `llm-clipper_llm_clipper` and polls `GetMcpServerStates` until `MCP_SERVER_STATUS_READY` with `>= 8` tools and zero errors (skips with a warning if `ANTIGRAVITY_LS_ADDRESS` / `ANTIGRAVITY_CSRF_TOKEN` are unset).
4. Verifies `clipper-daemon.exe` is alive from the installed plugin `bin/` directory (launching it silently if needed).
5. Verifies installed `SKILL.md` paths under `skills/` have no nested duplicates and emits a JSON summary.

## Governance Boundaries

- NEVER use `write_file` or `edit_file` directly on paths under `%USERPROFILE%\.gemini\config\`. Always edit source files inside the repository and deploy via `deploy_and_refresh.ps1` / `install_plugin.ps1`.
- NEVER touch `hooks.json`, `hook-guard.mjs`, `settings.json`, or plugins that belong to other projects.
- NEVER print or echo `$env:ANTIGRAVITY_CSRF_TOKEN`.

## Acceptance Gates

Confirm exit code `0` and verify all fields in the JSON output:
- `"hash_match": true`
- `"mcp_status": "MCP_SERVER_STATUS_READY"` (when LS env vars are present) and `"mcp_tool_count" >= 8`
- `"daemon_pid"` > 0 and `"daemon_path"` pointing to `...\plugins\llm-clipper\bin\clipper-daemon.exe`
- `"skills_installed"` contains `"llm-clipper/SKILL.md"` and `"llm-clipper-deploy/SKILL.md"` with no nested paths.
- `"customization_url"` is `"customization://llm-clipper"`.

## Step 6 / Final Disable -> Enable Handoff

Antigravity blocks `JetboxWriteState` from `run_command` subprocesses and forbids hand-editing `~/.gemini/config/config.json`. MCP servers and `dist/app.html` already hot-reload via `RefreshMcpServers`; whenever `plugin.json`, `skills/`, or `rules/` changed and a Disable -> Enable toggle is wanted, always end your reply with `[Visual Cue](customization://llm-clipper)` so the user can toggle Disable -> Enable live in two clicks without restarting.
