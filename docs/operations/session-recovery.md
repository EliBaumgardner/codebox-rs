# Recover the right session

First identify the host, project and last completed operation. If the connection failed during an edit, check `git status --short` and the affected files before repeating the request.

| Symptom | Action |
|---|---|
| The SSH terminal disconnected | Reconnect with the same launcher and project. The PC shell may still be running. |
| The shell is back but the UI closed | Check for a live daemon. `codebox-rig attach` picks the latest live socket. With multiple projects use `codebox-rig attach "$socket"` for the known one. |
| An in-flight turn must stop | Press Esc and inspect the last [trace event](trace-review.md). Cancellation does not undo disk changes. |
| The PC restarted | Treat in-memory state as lost. Review the workspace and active trace before starting a fresh session. |

The [daemon](../../crates/codebox-cli/src/daemon.rs) uses `CODEBOX_RUNTIME_DIR` or a `codebox-rig` folder in the system temporary directory. Check both regular tmux and `tmux -L codebox-link list-sessions` on the PC.

Only run `codebox-rig sessions sync` once all writers using that store have stopped. Sync processes the entire store.

[Session internals](sessions.md), [Operations](README.md)
