# Move Codebox development to the Linux desktop

**Decision pending cutover.** Keep one writable development checkout on the PC. The Mac supplies the terminal, keyboard and any macOS-only integrations. Builds, file edits, agent processes and long jobs run beside the model on the PC. The evaluator uses a separate identity and a frozen copy. Follow the [operator guide](REMOTE_DESKTOP_RUNBOOK.md) for commands and recovery.

## Starting point

On 2026-12-12 an SSH session from the Mac reached the Ubuntu x86-64 PC. The terminal displayed 80 columns, 24 rows and 256 colors with the fallback in the guide. Git, rsync, GNU Screen and Python were present. Rust, Cargo, the C++ build tools and the harness were absent from the SSH path. The development account could not use Docker. The PC had about 80 GiB free and the Mac had 1.7 GiB free. The Mac build directory occupied 26 GiB. Recheck these numbers before staging a copy.

The earlier desktop baseline used PC inference with Mac-hosted Linux workers. The PC already holds a model backup and result summaries under `~/codebox-eval/baseline-20261212/`. That directory is an archive. It is neither a working copy nor a working evaluator. No migration, launcher installation or desktop build is recorded here.

## Target layout

| Owner | Location | Purpose |
|---|---|---|
| Mac operator | Mac terminal, existing SSH client and `llmServer` | Connect, check provider status and run local desktop integrations |
| PC developer | `~/src/codebox-rs` and sibling projects such as `~/src/SequenceTree` | Authoritative Git working trees, build output and project-specific sessions |
| PC developer | `~/.local/share/codebox-rig/` | Active and archived sessions unless `CODEBOX_SESSION_DIR` overrides the path |
| Model operator | Existing PC inference service | Serve the pinned model and serialize benchmark access |
| Evaluator operator | Separate account with its own `~/controller/codebox-rs`, `~/plans/` and `~/runs/` | Own the pinned evaluator, worker images, plans, usage ledger and original evidence |
| Independent reviewer | Private storage outside developer and proposer access | Own unused confirmation cases and release decisions |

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

Run the [desktop build checks](REMOTE_DESKTOP_RUNBOOK.md#build-and-check-the-harness). Resolve the [Mac-specific CodeBox path](../ongoing-issues/home-path-hard-coded-in-harness-config.md) for any external refactoring tools. Test a disposable C++ project with a read-only question, a permitted edit, a refused edit, a compiler check and a follow-up that preserves the first fix. Verify actual files, trace, provider counts and session archive. Confirm clipboard behavior separately. Keep AppleScript, Swift and desktop app bridges on the Mac until a supported connection is tested.

Verify a named Screen session across laptop disconnect, network loss and reconnect during a turn. Check keyboard input, resize, cancellation, scrollback, project identity and duplicate prevention. Test the [daemon reattachment case](../ongoing-issues/tui-hot-reload-blocks-reattach-mid-turn.md) separately. Record what happens after a PC reboot.

**Exit condition.** The same live turn resumes after a laptop disconnect, one agent owns the project and a clean restart can recover the saved work.

### 4. Add the Mac launcher

Proposed files are `scripts/codebox-remote` and launcher tests under `scripts/tests/`. Keep [the local engine switcher](../scripts/codebox-switch.sh) available for rollback. Install a user-local `codebox` entry point only after checking for name collisions. Store host aliases and approved project paths in local configuration, with no credentials in Git.

| Proposed command | Contract |
|---|---|
| `codebox` | Attach the selected project session or create one when absent. Refuse ambiguous matches. |
| `codebox shell`, `codebox sessions`, `codebox status` | Open a remote shell, list live sessions or report host, storage, build and provider readiness |
| `codebox build`, `codebox test` | Run the documented remote checks and propagate the actual exit status |
| `codebox eval` | Submit an approved public plan ID to an independent queue once available. Return a run ID. Until then, direct the evaluator operator to the manual procedure. |
| `codebox sync` | Preview an explicit one-way export of selected files. Require a destination and reject conflicting edits. |

Test spaces in paths, unknown projects, two simultaneous launches, offline hosts, stale sessions, failed builds and unavailable providers. Use a terminal only for interactive commands. Preserve machine-readable output for automation. Never silently fall back to editing the Mac copy.

### 5. Qualify the independent evaluator

Use the [operator procedure](REMOTE_DESKTOP_RUNBOOK.md#run-an-isolated-baseline). Provision container access for the evaluator alone. Verify worker file ownership, isolation, pause and resume, timeouts, cleanup and usage accounting on Linux. Keep the proposer away from private cases, controller storage and container administration. If that separation cannot be demonstrated, retain the existing external evaluator.

**Exit condition.** Reproduce unchanged, reference and broken controls, then gather a fresh baseline. Validate an identical-build control and a manual candidate under the [calibration rules](EVALUATION_METHODOLOGY.md#calibration-before-search). A working desktop does not authorize optimization. Keep search disabled while discrimination, retention or cost evidence is insufficient.

### 6. Cut over or roll back

Record the final comparison, test results and authoritative host. Switch daily edits only after the desktop workflow passes. An independently hosted evaluator can remain in service if its location is recorded. Label the Mac checkout inactive and keep a verified backup. Reclaim regenerable Mac build output only after checking for active users and preserving any pinned binaries. Removing the original source or evidence is a separate decision.

If a check fails, follow [rollback](REMOTE_DESKTOP_RUNBOOK.md#roll-back-without-losing-work). Never overwrite a newer checkout with the original snapshot.
