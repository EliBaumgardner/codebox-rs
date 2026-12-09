# The Gemini and Codex command lines are sent the whole conversation at every step

**Status:** Open
**Priority:** P2
**Confidence:** Verified for the harness side (read and tested); not checked against either CLI
**Found:** 2026-12-08, working tree on `777f4a4`

## What happens

`GeminiCliBackend` and `CodexCliBackend` in `crates/codebox-rig-adapter/src/cli_driver.rs` declare `Continuity::ResendsHistory`. Every model step, including each tool call's follow-up, starts the CLI again and sends it the system prompt, the tool list and the whole conversation. `claude-cli` and `agy-cli` resume their CLI's saved session and send only the new messages (`AGENT_PROCEDURES.md`, *One contract for every model transport*). The user sees this in the status line as `sent=<n> full/0 resumed`, so it is no longer silent, but it is still the slow and costly path on long sessions.

## Evidence

- `cli_driver.rs`: `impl CliBackend for GeminiCliBackend` and `impl CliBackend for CodexCliBackend` each return `Continuity::ResendsHistory`. Their `build_invocation_with_resume` ignores the ID, which the driver never gives them.
- For `agy` the same gap was the cause of the 2026-12-07 failure: a 550 KB prompt for one short message, which the model read as one message and answered the earlier question (session `codebox-rig-repl-1796698288`; agy conversation `8e3f207b-f631-4edc-9b4c-bce0c60d4586`).

## What would settle it

For each CLI, find in its documentation, changelog or `--help` whether a headless run prints a session ID and accepts one to continue (Gemini CLI's `--resume`, `codex exec resume`). Confirm with two short runs, as was done for `agy` on 2026-12-08: the second run remembers the first, and an unknown ID fails with a non-zero exit. Then implement `Continuity::Resumes` with a test like `agy_cli_backend_runs_multi_turn_loop_and_strips_gemini_api_key`, or record here what the CLI lacks.
