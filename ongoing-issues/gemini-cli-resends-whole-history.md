# The Gemini command line is sent the whole conversation at every step

**Status:** Blocked: Google refuses the owner's account for Gemini CLI, so its resume cannot be checked
**Priority:** P2
**Confidence:** Verified for the harness side (read and tested) and for the refusal (live run, 2026-12-18)
**Found:** 2026-12-08, working tree on `777f4a4`

## What happens

`GeminiCliBackend` in `crates/codebox-rig-adapter/src/cli_driver.rs` declares `Continuity::ResendsHistory`. Every model step, including each tool call's follow-up, starts the CLI again and sends it the system prompt, the tool list and the whole conversation. `claude-cli`, `agy-cli` and, since 2026-12-18, `codex-cli` resume their CLI's saved session and send only the new messages (`AGENT_PROCEDURES.md`, *One contract for every model transport*). The status line shows it as `sent=<n> full/0 resumed`.

## Evidence

- `cli_driver.rs`: `impl CliBackend for GeminiCliBackend` returns `Continuity::ResendsHistory`, and its `build_invocation_with_resume` ignores the ID.
- Gemini CLI 0.46.0 `--help` lists `--resume` (by `latest` or an index number), `--session-id` (start a session under a given UUID) and `--list-sessions`.
- On 2026-12-18 a headless run from the driver's working folder (the temporary folder) first exited 55: "not running in a trusted directory". The backend now passes `--skip-trust`. The run then failed authentication: `IneligibleTierError: This client is no longer supported for Gemini Code Assist for individuals. To continue using Gemini, please migrate to the Antigravity suite of products`. `agy-cli` is that replacement and already resumes.

## What would settle it

With an account Gemini CLI accepts: start a run with `--session-id <uuid>`, then continue it with `--resume` and the same session, and confirm the second run remembers the first and that an unknown session fails with a non-zero exit. Then implement `Continuity::Resumes` with a test like `codex_cli_backend_resumes_its_thread_and_sends_only_the_new_messages`. If the account stays refused, remove the `gemini-cli` provider instead, since no step can run on it.

## Fixed for Codex (2026-12-18)

`CodexCliBackend` declares `Continuity::Resumes`. A first step runs `codex exec - --sandbox read-only --json`, reads the thread ID from the `thread.started` event, and later steps run `codex exec resume <id> -` with only the new messages. A step is no longer `--ephemeral`, because resume reads the thread from the Codex CLI's session folder; the harness's steps now appear in that folder. The reply's tokens and cached tokens come from the `turn.completed` event, and a `turn.failed` or `error` event is reported as the error. Checks: two direct runs with codex-cli 0.178.0 (the resumed run remembered the first; an unknown ID exited 1 with `no rollout found for thread id`), the tests `codex_cli_backend_resumes_its_thread_and_sends_only_the_new_messages` (fails with `ResendsHistory`) and `codex_events_give_the_thread_the_reply_and_the_tokens`, and one live harness turn whose second step sent only the 134-character tool result to the same thread.
