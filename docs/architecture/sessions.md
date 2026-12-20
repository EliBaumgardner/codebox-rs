# Session state and restart boundaries

[InteractiveSession::send](../../crates/codebox-rig-adapter/src/lib.rs) compacts if needed, classifies the turn and passes earlier messages and total spend into a fresh kernel app. On return it adopts the conversation and working directory, records touched paths and updates token and intervention totals.

Three kinds of state can diverge.

- **Harness state.** `SessionSnapshot` carries session data across restart. The daemon also keeps a presentation transcript and a UI draft.
- **Provider state.** A CLI may resume its own thread. Switching provider resets CLI continuity and selects a new compaction configuration.
- **Workspace.** Files persist independently. Dropping an in-flight turn signals cancellation. Its returned conversation is not adopted, but an earlier completed write may already be on disk.

Before repeating a cancelled repair, inspect the diff and last completed [trace event](../../docs/architecture/traces.md). After a display-only reload, compare the daemon session ID and draft. The [Rig terminal view](../../crates/codebox-rig-adapter/src/kernel_view.rs) instead keeps one kernel app across prompts.

[Snapshot tests](../../crates/codebox-rig-adapter/tests/session_snapshot.rs), [Session recovery](../../docs/operations/session-recovery.md), [Map](../../docs/architecture/README.md)
