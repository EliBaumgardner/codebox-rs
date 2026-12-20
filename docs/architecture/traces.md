# Reading a trace without overclaiming

[RunTraceWriter](../../crates/codebox-rig-adapter/src/lib.rs) appends scrubbed JSONL events. Each has a session ID, source and message. Calls, observations, usage and extra fields depend on the event. Join a tool call's `id` to `call_id` within its step. A provider can reuse an ID later.

[The recorder](../../crates/codebox-rig-adapter/src/kernel_run.rs) translates kernel names into the vocabulary used by the evaluator. For example, `edit` appears as `edit_file` and `shell` as `run_shell`. Look for a refusal or nonzero exit inside the observation. A tool request alone proves only intent. The kernel recorder can leave `full_content` unset. Even `sessions show --full` cannot reconstruct content never captured.

A side call, cutoff or held ending can consume tokens without producing a new user-facing answer. If `tokens_estimated` is true, the displayed count is unsuitable as a provider charge. Use [meter receipts](../../docs/architecture/accounting.md) to reconcile spend.

[SessionStore](../../crates/codebox-rig-adapter/src/session_store.rs) stages active files under `CODEBOX_SESSION_DIR` or the user's local CodeBox data directory. Completed sessions use Dropbox when available or the bounded local archive. Review content before sharing logs.

[Trace walkthrough](../../docs/operations/trace-review.md), [Capsules](../../docs/architecture/ledger.md), [Map](../../docs/architecture/README.md)
