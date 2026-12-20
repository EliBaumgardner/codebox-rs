# Mac to PC connection

Check which interface owns the session before launching another process. Use [daily use](../../docs/REMOTE_DESKTOP_RUNBOOK.md#daily-use) for interactive launchers.

| Mac command | What it reaches |
|---|---|
| `codebox-remote status` | Host, user, disk, toolchain, installed executable and model discovery |
| `codebox-remote sessions` | Shell tmux sessions |
| `codebox-remote codebox-rs` | The project's tmux shell under the PC development account |
| `codebox-remote shell` | Login shell without selecting a project |
| `codebox-remote test codebox-rs` | The remote workspace tests |

The [launcher](../../scripts/codebox-remote) reads `~/.config/codebox-remote/config`. `CODEBOX_REMOTE_CONFIG` selects another file. Host, project parent and project can be overridden individually. A second connection can join a shell whose directory has changed. Check `whoami`, `pwd` and Git status before editing.

**Build warning.** `codebox-remote build` runs `cargo build --release`. It can replace the binary used by the PC launcher. Use the [development build](verify.md) for local verification.

If the terminal type fails, try `TERM=xterm-256color codebox-remote codebox-rs`. Use terminal paste when the remote clipboard is unavailable.

[Launcher tests](../../scripts/tests/test-codebox-remote.sh), [Operations](README.md)
