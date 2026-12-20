# Operating the development PC from a laptop

Use the Mac terminal to work on the Linux PC. See [the current system](../project/state.md) for deployment status. Local inference works for the development and evaluator accounts. Full evaluator qualification is pending.

## Managed PC releases

Use [the promotion procedure](../eval-train/current/promotion.md) to change a managed binary. Direct release builds and reloads can change the same path outside the transaction. Check the release digest and active sessions before deployment. Investigate any unexpected change before continuing.

## Daily use

From the Mac home folder or the original Codebox checkout, run `codebox-neon` for the native Mac TUI connected to the PC daemon and the Gemini desktop app. Run `codebox-rig` for the same PC project with the local `coder` model. Both use the regular interactive write setting. Add `--mode readonly` for a read-only session. Keep the Mac unlocked with its lid open for desktop turns; the bridge wakes a sleeping display itself ([details](BRIDGE_NEON_PROMPT.md#display-sleep-and-screen-lock)). No Gemini CLI or Google API key is involved.

- The working directory on the PC is `/home/codebox/src/codebox-rs`. The Mac source tree is an inactive recovery copy. Keep edits in the PC checkout. To work from a shell there, run `codebox-remote codebox-rs`.
- Rerun the same command to reconnect after a disconnect. The PC keeps one interactive session per project in the separate `tmux -L codebox-link` server. The normal `codebox-remote sessions` list covers the shell server. Use `/exit` to end a session before switching launch options. A lost Gemini connection may require repeating the prompt after checking the diff.
- The standalone Mac client uses the packaged release and disables local Cargo hot reload. For PC-side automatic rebuilds, `/restart` and Linux directory completion, start with `codebox-neon --pc-terminal` in the Mac terminal. For that mode detach with Ctrl-b d and use terminal paste. Rebuild changed Mac UI code on a Mac before refreshing the native client. The daemon protocol fingerprint must match.
- Other Mac project directories keep local execution. Use `--pc` from another directory, `--pc-project NAME` for another existing folder under the PC's `~/src`, or `--local` as the first argument to run the standalone Mac harness. Local Claude CLI sign-in stays on the Mac. A PC connection failure exits without switching hosts.
- The Mac entry points live in `~/.local/bin` and use `~/.local/share/codebox-pc-client`. The PC runs [codebox-link](../scripts/codebox-link) and [codebox-forward](../scripts/codebox-forward) from `~/.local/libexec`. The bridge uses a private socket under `~/.local/state/codebox-link`. The Mac keeps chat metadata under `~/Documents/GitHub/.codebox-pc-bridge`. Requests and file replies are temporary. The [MCP setup](BRIDGE_NEON_PROMPT.md#the-reply-tool) is unchanged.
- To test transport without Gemini, run `python3 scripts/tests/test-codebox-link.py NAME` on the Mac against a disposable PC project. To run the Python suite on this PC, set `POLYGLOT_DIR=$HOME/.local/share/codebox-fixtures/polyglot-7e0611e` when running `python3 -m pytest -q tests` from `eval-train`.

## PC shell and diagnostics

**On the Mac**, check the destination before starting work.

```bash
codebox-remote status
codebox-remote sessions
codebox-remote codebox-rs
```

Expect account `codebox`, project `/home/codebox/src/codebox-rs`, a release timestamp and `model_access: coder authenticated`. A health response of 200 alone confirms reachability. The last command opens or rejoins [tmux](https://github.com/tmux/tmux/wiki/Getting-Started). If the account or folder differs, check the configuration. If a harness is already visible, continue there. Do not launch a duplicate.

**At a fresh PC shell prompt**, confirm the project before starting a read-only session. The [account launcher](../scripts/codebox-pc) selects the model automatically.

```bash
whoami
pwd
git status --short --branch
git rev-parse --short HEAD
codebox-rig --mode readonly
```

Check the first reply against a file on disk. For a task that needs edits, verify the checkout is the designated writer, then use `--mode write` in the intended project. Review the diff and run the project's tests before handing off. Detach with `Ctrl-b`, then `d`. Reopen the same project from the Mac to resume.

## What is where

| Account on the PC | Holds | Reached by |
|---|---|---|
| `codebox` (no sudo, no Docker) | `~/src/codebox-rs`, `~/src/CodeBox`, the Rust toolchain, `~/.treejev/config.json`, live sessions in `~/.local/share/codebox-rig/active/`, finished ones in `~/archive/codebox-rig/sessions/` | The laptop's SSH key, through `scripts/codebox-remote` |
| `evaluator` (Docker, private home) | `~/controller/`, `~/plans/` and `~/runs/` with the public provider checks | Evaluator operator only |
| The administrator account | The model service and its key, system packages | The laptop's SSH key |

The `codebox` account cannot read the other two home folders, run `sudo` or reach Docker. Agents run only as `codebox`.

The transfer excluded `eval-train/tasks/heldout/`, `eval-train/tasks/unverified/heldout/`, `eval-train/artifacts/`, `.eval-queue/`, `review/` and the laptop's `target/`.

## Connect

The Mac command uses a standalone copy of [scripts/codebox-remote](../scripts/codebox-remote). If it is missing from the shell path, use `./scripts/codebox-remote status` from the Mac checkout. The launcher reads `~/.config/codebox-remote/config` on the laptop. This is the current layout.

```
HOST=codebox@llm-server
PROJECTS=src
PROJECT=codebox-rs
```

| Command | What it does |
|---|---|
| `codebox-remote` | Attaches the default project's tmux session, making it when absent |
| `codebox-remote <project>` | The same for another folder under `~/src` on the PC |
| `codebox-remote shell` | A login shell on the PC |
| `codebox-remote sessions` | The tmux sessions running there |
| `codebox-remote status` | Host, account, free disk, toolchain, release timestamp, model health and authenticated discovery |
| `codebox-remote build [project]`, `codebox-remote test [project]` | Run `cargo build --bin codebox-rig` or `cargo test --workspace` in the selected project and return Cargo's exit status |

- An unknown project or a wrong argument exits with status 2 and makes no session.
- When the PC cannot be reached the command exits with status 3. It never works on a copy on the laptop.
- `CODEBOX_REMOTE_CONFIG` selects a different file. `CODEBOX_REMOTE_HOST`, `CODEBOX_REMOTE_PROJECTS` and `CODEBOX_REMOTE_PROJECT` override its values. Use one folder name per project. Spaces and slashes are rejected.
- A second connection joins the existing session. Dots become underscores in session names. Avoid names like `app.cli` and `app_cli` on the same host. Check `pwd` after attaching because an existing shell may have changed directories.
- There are no `eval` or `sync` launcher commands. Unknown single words are interpreted as project names.
- `scripts/tests/test-codebox-remote.sh` tests the launcher against a stand-in `ssh`.

If tmux cannot identify the terminal, try `TERM=xterm-256color codebox-remote codebox-rs` on the Mac. The [Ghostty fallback](https://ghostty.org/docs/help/terminfo) trades some display features for compatibility. For a broken full-screen view, use `--plain` on the next harness launch.

## Work in a session

New tmux sessions open in the project folder. On the PC, `~/.local/bin/codebox-rig` points to `~/.local/libexec/codebox-pc`. It starts `~/src/codebox-rs/target/release/codebox-rig` in the current directory. Running the raw release binary directly bypasses the account defaults.

- **Leave it running.** Detach with `Ctrl-b d`, or close the laptop. The session, the harness and a turn in flight continue on the PC. `codebox-remote` attaches again.
- **Copy.** `Ctrl+A` selects the input and `Ctrl+C` copies a selection. The text goes to the clipboard of the terminal on the laptop (the OSC 52 sequence, which `~/.tmux.conf` lets through with `set-clipboard on`). The laptop's terminal must allow programs to write its clipboard.
- **Paste.** Use the terminal's own paste. The harness's paste key reads the PC's clipboard, which has none.
- **Zoom.** Use the terminal's own zoom keys. `/zoom` drives a terminal program on the machine the harness runs on.
- **Refactor tools.** `refactor.*` and `tree-eval` come from `~/src/CodeBox` through a Python environment in `~/.local/share/codebox-venv`. `TREEJEV_PLUGIN_CODEBOX` names the CodeBox folder for the harness.
- **One writable checkout.** Use the PC checkout for Codebox development. Keep the old Mac checkout inactive. See [rollback](#roll-back-without-losing-work).

### Providers on the PC

| Provider | State for the `codebox` account |
|---|---|
| `openai` against the local model | The default command uses the OpenAI-compatible endpoint at `http://127.0.0.1:8080/v1` with alias `coder`. Inference stays on the PC. No subscription CLI login is required. |
| `claude-cli`, `agy-cli`, `gemini-cli`, `codex-cli` | Check availability on the selected host. Each needs its own CLI and sign-in. |
| `bridge` | Run through the Mac launcher. The PC bridge reaches the Mac desktop app through SSH. |

The turn classifier uses its own settings in `~/.treejev/config.json`. Keep credentials out of Git, prompts, plans and shell history. Do not run the harness as an administrator.

### Diagnose provider access

1. On the PC, run `command -v codebox-rig` and `codebox-rig --check-local-model`. Expect the user-local launcher and `coder authenticated`. This checks discovery without generating tokens.
2. If discovery succeeds but a session uses another model, check explicit provider, endpoint and model overrides. The launcher respects other providers and existing API settings. Start a fresh harness after changes. A running daemon retains its original configuration.
3. If the service is unreachable, the operator checks `llama-coder.service`. If health succeeds but authentication fails, verify the account setup below. Never copy the laptop passcode to either account. After recovery, ask about a known file in a disposable project and verify the answer against disk.

### Model operator configuration

The installed [llama.cpp build](https://github.com/ggml-org/llama.cpp/blob/b12556/common/arg.cpp) accepts an additional model key file alongside the original. The persistent systemd override at `/etc/systemd/system/llama-coder.service.d/40-codebox.conf` sets `LLAMA_ARG_API_KEY_FILE=/etc/codebox-model/llama.keys`. That file holds two independently generated model keys. Root owns the copies `codebox.key` and `evaluator.key` in the same directory. Each has mode 0640 with the matching account group. The service group reads the combined file. These credentials grant model service access without the shared remote desktop login. They carry no spending quota.

For rotation, the operator updates the account copy and the matching entry in the combined file together. Wait for an idle model, restart the service, then verify all three clients with `llmServer status` on the Mac, `codebox-remote status` and the evaluator check below. Repeat after upgrades. To withdraw the added access, remove only this drop-in, reload systemd and restart the idle service. Verify the original laptop login. Restore the previous launcher symlink to the raw release binary if needed.

## Recover a session

| What happened | What to do | Run |
|---|---|---|
| The laptop lost its connection or slept, during a turn or not | `codebox-remote`. The turn went on without a client and its reply is on screen. | SSH disconnect tested mid-turn |
| The harness UI closed and the shell prompt is back | Use `codebox-rig attach` if there is only one live daemon. Otherwise pass the known socket as `codebox-rig attach "$socket"`. The default picks the latest live socket and may select another project. | UI termination and reattachment tested |
| The UI reloaded itself after a source change | Nothing. The conversation and unsent input return. | Yes, between turns |
| A turn must stop | `Esc`. | Stopped within 3 seconds in the migration test |
| A session was killed without quitting | Check for live daemons first. Use the archive procedure below. | Archive tested |
| The PC restarted | Treat all in-memory sessions as lost. Check the working tree and traces in `~/.local/share/codebox-rig/active/` before restarting. Verify whether the last edit already landed. | *Not run* |

The default daemon socket directory is `${TMPDIR:-/tmp}/codebox-rig` unless `CODEBOX_RUNTIME_DIR` overrides it. Check `tmux list-sessions` and `pgrep -x codebox-rig` on the PC before archiving. If any daemon is running, identify its project and reconnect or let it finish. [Session sync](../crates/codebox-rig-adapter/src/session_store.rs) processes all active traces in the configured store. Only run `codebox-rig sessions sync` after all writers have stopped. Verify the result with `codebox-rig sessions list`. A saved transcript does not restore an interrupted process.

## Build and check the harness

Run from `~/src/codebox-rs` on the PC. The Mac shortcuts `codebox-remote build` and `codebox-remote test` cover the first two commands only. For a long build that must survive a disconnect, run it inside the project tmux session.

```bash
cargo build --bin codebox-rig
cargo test --workspace
cargo xtask check-boundaries
cargo clippy -p codebox-guardrails -p codebox-runtime -p codebox-cxx -p codebox-rig-adapter --all-targets
cargo clippy -p codebox-cli --all-targets
```

- **PC prerequisites.** `tmux build-essential clang clangd clang-tidy clang-format clang-tools libclang-dev python3-clang cmake ninja-build pkg-config python3-venv python3-pip` from apt, and stable Rust from rustup for the `codebox` account. apt's own cargo is older than the workspace's `rust-version`.

## Isolated evaluations

Use the [execution checklist](../eval-train/EVALUATION_PLAYBOOK.md) and [operator index](../eval-train/current/README.md). Keep private inputs, workload reservations and signed decisions under the evaluator account. Verify that the solver cannot read them. Confirm the exact worker image, tool policy and route before dispatch. Access checks do not authorize a campaign.

## Roll back without losing work

1. Pause writers on both hosts. If the PC is unreachable, assume it may have newer work. Preserve the Mac checkout and use a separate branch for urgent edits until reconciliation is possible.
2. In each checkout, record `git rev-parse HEAD`, `git status --short --branch --untracked-files=all`, `git diff --cached --stat` and `git diff --stat`. Inventory required ignored material separately. Keep a verified backup of both sides before merging. A plain diff omits staged changes, untracked files and binary contents.
3. Prefer a reviewed handoff commit on a separate PC branch. On the Mac, [fetch](https://git-scm.com/docs/git-fetch) with `git fetch pc`, inspect `git branch -r` and compare the intended branch with local HEAD. Reconcile changes in a clean recovery checkout. Fetching alone never transfers uncommitted work.
4. If commits are unavailable, preserve the base SHA and separate [binary diffs](https://git-scm.com/docs/git-diff) using `git diff --cached --binary` and `git diff --binary`. Also transfer reviewed untracked files and necessary ignored data with checksums. Restore the staged patch first with `git apply --index`, then the working patch with `git apply`. Skip empty patches. Use `git apply --check` before each step and stop on conflicts.
5. Compare status, staged and working changes, hashes and required artifacts to the records. Rebuild on the destination host and run the relevant tests before resuming. Record the new primary host. Keep the other checkout inactive. Never mirror an older tree over newer work.
