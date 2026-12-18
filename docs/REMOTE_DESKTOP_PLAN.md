# Move Codebox development to the Linux desktop

**The PC is the primary Codebox development checkout as of December 13.** Start with [daily use](REMOTE_DESKTOP_RUNBOOK.md#daily-use). The Mac retains the native client, Gemini desktop app and a recovery copy. Existing local sessions remain local. PC reboot recovery and independent evaluator qualification remain open. Follow the [operator guide](REMOTE_DESKTOP_RUNBOOK.md) for daily commands and the [phase record](#record) for outstanding checks.

The goal is one writable development checkout on the PC. The Mac supplies the terminal, keyboard and macOS-only integrations. The PC runs builds, agents and long jobs beside the model. The evaluator needs a separate identity and a frozen copy.

## Starting point

On 2026-12-12 an SSH session from the Mac reached the Ubuntu x86-64 PC. Git, rsync, GNU Screen 4.09 and Python were present. Rust, Cargo, the C++ build tools, tmux and the harness were absent. The original SSH account had administrative access. A separate development identity was necessary to keep evaluator files private. The PC had about 80 GiB free and the Mac had 1.5 GiB free. The Mac build directory occupied 26 GiB.

The December 12 baseline used PC inference with Mac-hosted Linux workers. The administrator's `~/codebox-eval/baseline-20261212/` holds a model backup and result summaries. That archive predates the Linux checkout. It cannot establish a PC-only baseline.

## Target layout

| Owner | Location | Purpose |
|---|---|---|
| Mac operator | Mac terminal, existing SSH client, `scripts/codebox-remote` and `llmServer` | Connect, check provider status and run local desktop integrations |
| PC developer (`codebox`, no sudo or Docker) | `~/src/codebox-rs`, `~/src/CodeBox` | Authoritative Git working trees, build output and project-specific sessions. Agents run only here. |
| PC developer | `~/.local/share/codebox-rig/active/` and `~/archive/codebox-rig/sessions/` | Active and archived sessions. The PC has no Dropbox, so `CODEBOX_DROPBOX_DIR` names the archive folder and nothing copies it off the PC. |
| Model operator (administrator) | Existing PC inference service | Serve the pinned model, hold its key and serialize benchmark access |
| Evaluator operator (`evaluator`, Docker access and private home) | `~/controller/`, `~/plans/` and `~/runs/` | Own the pinned evaluator, worker images, plans, usage ledger and original evidence |
| Independent reviewer | Private storage outside developer and proposer access | Own unused confirmation cases and release decisions |

C++ projects that build macOS plugins, such as SequenceTree (AU, VST3 and Standalone, tested in a macOS host), stay on the Mac. A build on the PC checks only a Linux configuration.

Use SSH for the interactive terminal and one-way transfers for explicit imports and exports. Avoid editing one checkout from two hosts. A shared filesystem would also put network latency on every compiler and file operation. Keep the existing Rust CLI, daemon and [provider interface](../README.md#model-providers). A Mac launcher should only select a host, project and session. Keep policy and model execution in the harness.

## Implementation order

Complete each phase before depending on it. Record the date, operator, host, input revisions, checks, result and evidence path for each phase. Keep private evidence outside Git.

### 1. Preserve the Mac state

- Pause writers, including agent sessions, builds and archive jobs. List every worktree, branch, submodule, local commit, staged change, deletion, untracked file and required ignored file. Include local-only docs, C++ inputs and the full evaluation history. Check Dropbox for archives previously moved off disk.
- Create a recoverable snapshot on storage with sufficient capacity. Include Git objects, refs, index and working files. Keep credentials, machine configuration, private tests and provider state in their existing protected stores. Review Git history and local configuration before copying to any new account.
- Record Git status, the staged and unstaged diffs, file hashes, executable bits and symlink targets. Check for Git LFS objects, linked worktrees, absolute paths and case-sensitive filename differences. Resolve any exceptions before transfer.

**Exit condition.** The operator can restore an independent copy including an uncommitted edit, an untracked file and an ignored report. The Mac is still authoritative.

### 2. Stage the desktop

- Confirm disk capacity for source, caches, native builds, worker images and rollback. Provision stable Rust meeting [Cargo.toml](../Cargo.toml), the components in [rust-toolchain.toml](../rust-toolchain.toml), a Linux linker, C/C++ compilers, CMake, Ninja, pkg-config and required development libraries. Configure provider access locally on the PC. Check the configured model digest and streaming usage.
- Transfer a reviewed snapshot into a new staging directory on the PC. Use Git for history and a reviewed file manifest with rsync over SSH for the working state. Restore index state and deletions explicitly. A clone alone loses local work. Avoid mirroring with deletion. Recreate platform-specific hooks, virtual environments and caches. Never reuse Mac binaries, sockets or live locks.
- Compare the staged copy against phase 1. Verify Git objects, refs, index, status, content hashes, modes and symlinks. Account separately for intentional exclusions. Repeat the check after stopping any remaining writers. Rename the verified staging directory to the target only if that path is unused.

**Exit condition.** No unexplained differences. The historical reports can be opened and the original Mac snapshot remains intact.

### 3. Prove the Linux harness

Run the [desktop build checks](REMOTE_DESKTOP_RUNBOOK.md#build-and-check-the-harness). For any external refactoring tools, set `TREEJEV_PLUGIN_CODEBOX` to CodeBox's folder; without it the harness uses `~/Documents/GitHub/CodeBox`, then the plugin registry (`default_codebox_dir` in `crates/codebox-rig-adapter/src/config.rs`). Test a disposable C++ project with a read-only question, a permitted edit, a refused edit, a compiler check and a follow-up that preserves the first fix. Verify actual files, trace, provider counts and session archive. Confirm clipboard behavior separately. Keep AppleScript, Swift and desktop app bridges on the Mac until a supported connection is tested.

Verify a named tmux session across laptop disconnect, network loss and reconnect during a turn. Check keyboard input, color, resize, cancellation, scrollback, project identity and duplicate prevention. Test daemon reattachment separately (a mid-turn TUI reload and a `daemon.rs` restart passed live on the Mac on 2026-12-18). Record what happens after a PC reboot.

**Exit condition.** The live turn continues through a laptop disconnect, one agent owns the project and saved work is recoverable after a clean restart.

### 4. Add the Mac launcher

The launcher is `scripts/codebox-remote`, tested by `scripts/tests/test-codebox-remote.sh`. Keep [the local engine switcher](../scripts/codebox-switch.sh) available for rollback. The user-local entry point is `codebox-remote`. Store host aliases and approved project paths in local configuration, with no credentials in Git.

| Command | Contract | State |
|---|---|---|
| `codebox-remote [project]` | Attach the project's session or create one when absent. Only an exact folder name is taken. | Built |
| `codebox-remote shell`, `sessions`, `status` | Open a remote shell, list live sessions or report host, storage, build and provider readiness | Built |
| `codebox-remote build`, `test` | Run the remote build or tests and propagate the actual exit status | Built |
| Proposed `eval` | Submit an approved public plan ID to an independent queue and return a run ID. | Pending phase 5 |
| Proposed `sync` | Preview an explicit one-way export of selected files. Require a destination and reject conflicting edits. | Pending. Currently fetch commits through the Mac's `pc` Git remote. |

Test spaces in paths, unknown projects, two simultaneous launches, offline hosts, stale sessions, failed builds and unavailable providers. Use a terminal only for interactive commands. Preserve machine-readable output for automation. Never silently fall back to editing the Mac copy.

### 5. Qualify the independent evaluator

Use the [operator procedure](REMOTE_DESKTOP_RUNBOOK.md#run-an-isolated-baseline). Provision container access for the evaluator alone. Verify worker file ownership, isolation, pause and resume, timeouts, cleanup and usage accounting on Linux. Keep the proposer away from private cases, controller storage and container administration. If that separation cannot be demonstrated, retain the existing external evaluator.

**Exit condition.** Reproduce unchanged, reference and broken controls, then gather a fresh baseline. Validate an identical-build control and a manual candidate under the [calibration rules](EVALUATION_METHODOLOGY.md#calibration-before-search). A working desktop does not authorize optimization. Keep search disabled while discrimination, retention or cost evidence is insufficient.

### 6. Cut over or roll back

1. Pause writers on both hosts. Complete the phase 1 restore test and compare the checkouts again. Resolve any drift, including staged and untracked files. Record any accepted exception explicitly.
2. Record the owner, date, authoritative host, SHA, outstanding changes, backup location, test evidence and evaluator host in a private handoff note. Mark the Mac checkout inactive only after the owner switches daily edits. The existing external evaluator can remain in service while phase 5 is pending.
3. Preserve the Mac launcher. The original symlink pointed into the Mac checkout. Before relocating that checkout, install an independent copy of `scripts/codebox-remote` on the Mac and verify `codebox-remote status` again.
4. Reclaim regenerable Mac build output only after checking for active users and preserving any pinned binaries. Removing the original source or evidence is a separate decision.

If a check fails, follow [rollback](REMOTE_DESKTOP_RUNBOOK.md#roll-back-without-losing-work). Never overwrite a newer checkout with the original snapshot.

## Record

The December 12 and 13 migration record covers `b67c269` plus the working changes at the time. The [operator guide](REMOTE_DESKTOP_RUNBOOK.md#build-and-check-the-harness) distinguishes earlier live checks from the December 13 verification. Repeat the comparison before switching hosts.

| Phase | Result | What was checked | What is left |
|---|---|---|---|
| 1. Preserve the Mac state | Passed in part | No writer was running. The working tree, Git objects, index, local-only docs and private parity fixtures were copied. A checksum comparison found no differing file, and HEAD, status, tracked-file count and executable bits matched. | An independent backup and test restoration are pending. The Mac checkout remains the fallback. Evaluator-private files were left on the Mac only. |
| 2. Stage the desktop | Passed | Toolchain installed, copy verified in a staging folder and renamed to `~/src/codebox-rs`. `cargo test --workspace` passes except one test bound to the recording machine (`flow_parity`, fixed 2026-12-13). | Provider CLIs for the `codebox` account. |
| 3. Prove the Linux harness | Partial | Read-only, refused-edit, permitted-edit and follow-up turns on a disposable C++ project. Reconnection during a turn, UI recovery, cancellation, resize, clipboard, automatic UI reload and session archive. | PC reboot, reload during a running turn and a daemon change requiring `/restart`. |
| 4. Add the Mac launcher | Passed | The launcher's tests, and each command against the PC, including an unknown project and an unreachable host. | `eval` and `sync` are not built. |
| 5. Qualify the independent evaluator | Calibration failed | The [December 13 PC evaluation](../eval-train/results/2026-12-13-panel01.md) verified the worker, 114 Python tests, repeated baselines and a 99-attempt comparison. | Resolve context overflows, episode budget overruns and repository reference failures. Repeat calibration before enabling search. |
| 6. Cut over or roll back | Development switched | Both checkouts started at `b67c269`. Restored the Mac snapshot, archived the PC state, recovered the original cpp_layers inputs and transferred the TUI and public tasks. The Mac launchers now use the PC from home and codebox-rs. | Keep the Mac fallback for existing sessions. Verify any later Mac edits separately before retiring it. |
