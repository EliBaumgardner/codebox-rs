# Engineering Brief: Complete & Test the `codebox-rs` <-> Gemini Desktop (Neon) Bridge

## Objective
Enable running **Gemini 4 Neon** (from the user's Google AI Pro subscription in the Gemini macOS desktop app) as the backing model for `codebox-rig` (`/Users/elibaumgardner/Documents/GitHub/codebox-rs/target/release/codebox-rig`) with **one simple launch command** and a **repeatable automated self-test** that verifies every layer before live use.

## What Is Already Built & Verified in `codebox-rs`
Do not rebuild the Rust bridge server—it is already implemented and passing 36/36 tests in:
- `crates/codebox-rig-adapter/src/bridge_driver.rs`
- `crates/codebox-rig-adapter/src/lib.rs`
- `crates/codebox-rig-adapter/src/config.rs`
- `crates/codebox-cli/src/tui.rs`
- `crates/codebox-cli/src/main.rs`

### Current Bridge Contract
- **Provider**: `--provider bridge --model gemini-4-neon` (or `/provider bridge gemini-4-neon` in the TUI).
- **Localhost HTTP Server** (binds `127.0.0.1:7878` by default, configurable via `CODEBOX_BRIDGE_PORT` or `/bridge port <n>`):
  - `GET /health` -> `200 {"status":"ok","bridge_dir":"..."}`
  - `GET /turn/next` -> `200 <BridgeTurnRequest JSON>` when a turn is waiting (marks turn as `claimed`), or `204 No Content` when idle.
  - `POST /turn/<turn_id>/reply` (or `POST /reply`) -> `200 {"status":"accepted","turn_id":"..."}` (returns `409` on `turn_id` mismatch or no pending turn).
- **File-Drop Mirror** (for sandboxed desktop agents where `curl` to localhost is blocked):
  - `<project_dir>/.codebox/bridge/session.json` — active URL and file paths.
  - `<project_dir>/.codebox/bridge/request.json` — exact same `BridgeTurnRequest` JSON as `GET /turn/next`.
  - `<project_dir>/.codebox/bridge/response.json` — write the reply JSON here; `BridgeDriver` polls every 80ms, consumes it, and deletes both `request.json` and `response.json`.
- **Reply JSON Contract** (both HTTP and file-drop):
  ```json
  {
    "turn_id": "<turn_id from request.json>",
    "text": "<concise note or final answer>",
    "tool_calls": [
      {"id": "call_1", "name": "search_files", "arguments": {"pattern": "..."}}
    ]
  }
  ```
  Leave `"tool_calls": []` when returning the final user-facing answer.
- **Nudge Hook**:
  - When a turn is not claimed via `GET /turn/next` within `CODEBOX_BRIDGE_NUDGE_DELAY_MS` (default `1500` ms), `BridgeDriver` runs `CODEBOX_BRIDGE_NUDGE_CMD` via `sh -c` with these environment variables:
    - `CODEBOX_BRIDGE_TURN_ID`
    - `CODEBOX_BRIDGE_URL`
    - `CODEBOX_BRIDGE_REQUEST_FILE`
    - `CODEBOX_BRIDGE_RESPONSE_FILE`
    - `CODEBOX_BRIDGE_MODEL`
  - TUI commands already wired: `/bridge status`, `/bridge nudge <on|off|notify|cmd <command>|test>`, `/bridge port <n>`, `/bridge timeout <secs>`, `/bridge delay <ms>`.

## What You Need to Build

### 1. macOS Desktop Nudger (`scripts/bridge-nudge.sh`)
Create an executable script `/Users/elibaumgardner/Documents/GitHub/codebox-rs/scripts/bridge-nudge.sh` that:
1. Detects the exact macOS application name for the Gemini desktop app (inspect `/Applications` and running processes; allow override via `CODEBOX_BRIDGE_APP`, defaulting to the detected app name).
2. Supports `--dry-run` (prints the exact nudge prompt and exits 0) and `--check` (verifies macOS Accessibility permission for System Events and exits non-zero with a clear actionable message if not granted).
3. In normal mode:
   - Captures the currently frontmost app name and current clipboard.
   - Copies a concise single-line trigger prompt to clipboard:
     `Process codebox-rig bridge turn ${CODEBOX_BRIDGE_TURN_ID}: read ${CODEBOX_BRIDGE_REQUEST_FILE} and write the JSON reply {"turn_id":"${CODEBOX_BRIDGE_TURN_ID}","text":"...","tool_calls":[...]} to ${CODEBOX_BRIDGE_RESPONSE_FILE}.`
   - Activates the Gemini desktop app, pastes (`Cmd+V`), presses Return, restores the previous clipboard, and restores focus to the previous terminal app (unless `CODEBOX_BRIDGE_RETURN_FOCUS=0`).
   - Exits non-zero with a clear stderr message if Accessibility permission is denied or the target app is not running (`BridgeDriver` captures stderr and surfaces it in the TUI).

### 2. Single-Command Launcher (`scripts/codebox-neon`)
Create an executable wrapper `/Users/elibaumgardner/Documents/GitHub/codebox-rs/scripts/codebox-neon` (and optionally symlink to `~/.local/bin/codebox-neon`) so the user only runs one command in any repo:
- Defaults `CODEBOX_BRIDGE_NUDGE_CMD` to `/Users/elibaumgardner/Documents/GitHub/codebox-rs/scripts/bridge-nudge.sh`.
- Runs `scripts/bridge-nudge.sh --check` first (printing a clear warning if Accessibility permission is missing, rather than hanging silently).
- Execs `/Users/elibaumgardner/Documents/GitHub/codebox-rs/target/release/codebox-rig --provider bridge --model gemini-4-neon "$@"`.
- Optionally update `BridgeSettings::from_env()` in `crates/codebox-rig-adapter/src/bridge_driver.rs` so switching to `/provider bridge` in a normal `codebox-rig` session can also discover `scripts/bridge-nudge.sh` automatically.

### 3. Desktop Neon Session Bootstrap Prompt (`docs/BRIDGE_NEON_PROMPT.md`)
Write a short, copy-pasteable bootstrap prompt the user pastes once into a fresh Neon chat in the Gemini desktop app (with Connected Folders access to `/Users/elibaumgardner/Documents/GitHub`), instructing Neon:
- Whenever nudged with a `codebox-rig bridge turn <turn_id>` message, read `<request_file>` in full.
- Do **not** edit repository files directly—act purely as the reasoning engine for `codebox-rig` by emitting `tool_calls` matching the schemas in `request.json` (or `tool_calls: []` with the final answer in `text`).
- Write the reply JSON atomically to `<response_file>` (matching `turn_id` verbatim) and reply in desktop chat with a single short confirmation (`Done: <turn_id>`).

### 4. Repeatable Automated Test Suite (`scripts/test-bridge.sh`)
Create an executable test script `/Users/elibaumgardner/Documents/GitHub/codebox-rs/scripts/test-bridge.sh` that runs 3 isolated checks and prints a clear PASS/FAIL summary:
1. **Check 1 — HTTP Round-Trip (Automated, No GUI)**: Launches `target/release/codebox-rig --provider bridge --project-dir <tmp_cpp_repo> -p "find render"` with an ephemeral port, runs a background mock worker that polls `GET /turn/next`, replies turn 1 with a `search_files` tool call and turn 2 with a final answer via `POST /turn/<id>/reply`, and asserts `codebox-rig` exits 0 with the expected `file:line` result.
2. **Check 2 — File-Drop + Nudge Hook (Automated, No GUI)**: Launches `codebox-rig --provider bridge` with a mock `CODEBOX_BRIDGE_NUDGE_CMD` that writes `response.json` when invoked, asserting the nudge hook fired automatically and `codebox-rig` completed the turn.
3. **Check 3 — macOS Nudger Preflight**: Runs `scripts/bridge-nudge.sh --check` and `scripts/bridge-nudge.sh --dry-run` to confirm the target Gemini app is installed/running and Accessibility permissions are granted before live testing.

## Definition of Done
- `cargo test --workspace` passes in `/Users/elibaumgardner/Documents/GitHub/codebox-rs`.
- `scripts/test-bridge.sh` passes all 3 checks cleanly.
- Running `codebox-neon` in any repo (e.g. `SequenceTree`) and typing `hello` automatically nudges the open Gemini desktop Neon chat, receives Neon's reply via `.codebox/bridge/response.json`, and displays it in the `codebox-rig` TUI with zero manual `curl` commands.
