# Which process owns the conversation?

[main.rs](../../crates/codebox-cli/src/main.rs) chooses a front. All routes use the Rig kernel, but they differ in how long the app lives and where history is held.

| Entry | Owner and lifetime |
|---|---|
| `-p` | `headless` constructs a configured run for one prompt. `--json` controls the final output and `--trace-out` records steps. |
| `--plain` or `--session-jsonl` | A persistent session sends successive prompts through individual kernel runs. JSONL input takes one JSON string per line. |
| Default terminal | The client renders the transcript. The daemon owns the session and sends snapshots, entries and status changes. |
| `--rig-view` | [run_view](../../crates/codebox-rig-adapter/src/kernel_view.rs) keeps one app in process and classifies each incoming turn. |

## When a message looks duplicated

Compare the trace with [ClientCommand and DaemonEvent](../../crates/codebox-cli/src/daemon.rs). A snapshot can contain existing entries. An `EntryAdded` event appends one, while `EntriesReplaced` replaces a set. Count submissions and agent steps before concluding that the model ran twice. A held answer can also lead to a new model step.

`ClearTranscriptOnly` affects presentation. A full restart uses `RestartState` and a separate UI draft. Check [session recovery](../../docs/operations/session-recovery.md) before resending a prompt.

[Kernel stages](kernel.md), [Terminal tests](../../crates/codebox-rig-adapter/tests/kernel_view.rs), [Map](README.md)
