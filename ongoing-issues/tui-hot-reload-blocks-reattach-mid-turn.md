# TUI hot-reload blocks reattach during an active agent turn

- **Status:** Fixed in the working tree on 2026-12-07; closes once the live check under *Remaining check* passes.
- **Priority:** P1. Live TUI hot-reloading is a core iteration mechanism, and it hangs on a blank terminal whenever an agent running inside the harness edits `crates/codebox-cli/` mid-turn.
- **Confidence:** Verified. Reproduced against the daemon binary with a stand-in `claude` that sleeps 12s: a client connecting mid-turn got no snapshot until the turn ended.
- **Found:** 2026-12-07, at `c149f0d` plus uncommitted working-tree changes

## Fix (2026-12-07)

Validation found two more defects on the same path, fixed with it:

- **Esc lost after a mid-turn slash command.** `/status`, `/mode`, `/cd`, `/provider`, `/compact`, `/clear`, `/bridge` and `/capsule` awaited the session lock in the daemon's command loop, so a CancelTurn queued behind them was dropped.
- **A full `/restart` lost the start of the session trace.** `PrepareFullRestart` set `shutting_down`, so the old daemon archived the trace. The resumed daemon's final archive then overwrote it.

What changed:

- `daemon.rs`, `DaemonSharedState`: keeps the session id and the last status read from the session. The accept loop builds each client's snapshot from these, without the session lock, inside the per-connection task. The snapshot and the event subscription are taken under one state lock, and every `EntryAdded` is sent under it.
- `daemon.rs`, `handle_daemon_prompt`: while a turn runs, a slash command other than `/sessions` no longer waits for the session. `/status` answers from the kept status; the others reply that they were not run.
- `daemon.rs`, `PrepareFullRestart`: no longer sets `shutting_down`, so only the final quit archives the session.
- `daemon.rs`: the snapshot carries `daemon_fingerprint`, an FNV-1a hash of `daemon.rs` built into the binary. `DaemonClient::connect` times out after 10s on the first line and names a fingerprint mismatch when the snapshot cannot be read.
- `tui.rs`, `RigBuild::locate`: canonicalizes `current_exe`.
- `tui.rs`, `run_tui_client`: the watcher starts from the source time the binary was built from: the binary's time, or the time carried in the ui-draft after a hot-reload. A build starts only between turns, after the sources have been quiet for 400 ms. A finished build is swapped in only when no turn is running.
- `tui.rs`, `settle_hot_reload_build`: when `daemon.rs` on disk differs from the running daemon's fingerprint, it asks for `/restart` instead of swapping only the TUI. A build that did not relink the binary is not swapped in. `/restart` does a full restart when the daemon is stale.
- `main.rs`: a hot-reload carries the launch arguments in `CODEBOX_RIG_ORIGINAL_ARGS`, so a later full restart reuses them.

Checks run:

- `daemon::tests::daemon_answers_reattach_and_cancel_while_a_turn_holds_the_session` and `daemon::tests::full_restart_leaves_the_session_trace_for_the_resumed_daemon` both fail with the old behaviour put back in a scratch copy, and pass now.
- `cargo test --workspace`: 180 passed.
- The socket probes against `target/debug/codebox-rig` now show a mid-turn snapshot in 0.00 s and Esc cancelling at once after `/status`. The archive kept both the pre-restart and the post-restart prompt.

## Remaining check

The full TUI hot-reload has not been run in a real terminal. To run it:

1. Start `codebox-rig` from `target/debug` or `target/release`.
2. While a turn runs, edit `crates/codebox-cli/src/tui.rs`.
3. Confirm the swap waits for the turn to end, then comes up with the conversation and unsent input intact, and that `ui-draft-*.json` is consumed.
4. Edit `daemon.rs` and confirm the TUI asks for `/restart` instead of swapping.

When this check passes, delete this file and its row.

## What happens

When an agent running inside the daemon/TUI edits `crates/codebox-cli/src/tui.rs` while its turn is still in flight:

1. The TUI's 500ms source watcher detects the newer mtime and spawns `cargo build -p codebox-cli` in the background.
2. As soon as the build finishes, the TUI exits its event loop—even while `app.busy_label.is_some()`—saves `ui-draft-<session_id>.json`, drops `TerminalGuard` (leaving the alternate screen), and `exec()`s the rebuilt `codebox-rig --attach <sock> --ui-draft <draft>`.
3. On reattach, the new TUI calls `DaemonClient::connect(&socket_path).await?` before consuming the draft file or entering the alternate screen.
4. On the daemon side, the socket accept loop locks `accept_session.lock().await` before sending the initial `DaemonEvent::Snapshot`. Because the in-flight agent turn holds `session_arc.lock().await` for the entire duration of `s.send(&prompt).await`, the accept loop blocks until the turn finishes.
5. The newly `exec()`'d TUI sits frozen on a blank cooked-mode terminal with no UI and no status message, which looks like a crash. Any manual `codebox-rig attach` during the same turn also blocks because `accept_session.lock().await` runs directly inside the `listener.accept()` loop rather than in a per-connection task.

Three related hot-reload defects compound this during iterative TUI development:

- **Stale binary on startup silently skips auto-rebuild:** On startup, `last_seen_tui_src` is initialized to the current source mtime, and the startup staleness notice only prints when `!app.hot_reload_enabled`. If a source file was saved after the last build (for example after killing a hung hot-reload), launching `codebox-rig` again neither warns nor rebuilds.
- **Symlinked binary disables hot-reload:** `RigBuild::locate()` inspects `std::env::current_exe().parent()` without canonicalizing `exe`. Launching through a symlink such as `~/.local/bin/codebox-rig` yields parent `"bin"` instead of `"release"` or `"debug"`, so `RigBuild::locate()` returns `None`.
- **Missing debounce and daemon-protocol staleness check:** Multi-edit turns trigger `cargo build` on the first write with no debounce, and `RigBuild::is_harness_stale()` does not check `crates/codebox-cli/src/daemon.rs`, so daemon protocol edits trigger a TUI-only hot-reload against an older daemon process.

## Evidence

### Code citations

- **Agent turn holds `session` mutex for the full turn** — `crates/codebox-cli/src/daemon.rs:1308-1312`:
  ```rust
  *active_task = Some(tokio::spawn(async move {
      let mut s = session_arc.lock().await;
      let res = s.send(&prompt).await.map_err(|e| format!("{e:#}"));
      let _ = tx.send(DaemonWorkerEvent::TurnComplete(res));
  }));
  ```
- **Daemon accept loop blocks on the same `session` mutex before sending `Snapshot`** — `crates/codebox-cli/src/daemon.rs:355-367`:
  ```rust
  let accept_handle = tokio::spawn(async move {
      while let Ok((stream, _)) = listener.accept().await {
          let snap = {
              let s = accept_session.lock().await;
              let st = accept_state.lock().await;
              st.snapshot(&s)
          };
  ```
- **TUI triggers hot-swap immediately on build completion without checking `busy_label`** — `crates/codebox-cli/src/tui.rs:2886-2890`:
  ```rust
  if app.pending_hot_reload && !app.input_mouse_dragging && !app.transcript_mouse_dragging {
      app.pending_hot_reload = false;
      app.loop_state = LoopState::HotReload;
      break;
  }
  ```
- **Reattaching TUI blocks in `DaemonClient::connect` before loading/removing `ui-draft` or entering the alternate screen** — `crates/codebox-cli/src/tui.rs:2814-2820` and `2850-2851`:
  ```rust
  let (mut client, snapshot) = DaemonClient::connect(&socket_path).await?;
  ...
  if let Some(draft_path) = ui_draft_path
      && let Ok(draft) = UiDraftState::load_and_remove(&draft_path)
  ```
- **Startup staleness check is gated on `!app.hot_reload_enabled` while `last_seen_tui_src` already equals the newer mtime** — `crates/codebox-cli/src/tui.rs:2832-2841` and `2898-2901`:
  ```rust
  let mut last_seen_tui_src = build.as_ref().and_then(|b| b.tui_source_time());
  ...
  if b.is_tui_stale() && !app.hot_reload_enabled {
  ...
  && last_seen_tui_src.is_none_or(|prev| cur_mtime > prev)
  ```
- **`RigBuild::locate()` does not canonicalize `exe` before checking `profile_dir`** — `crates/codebox-cli/src/tui.rs:1281-1287`:
  ```rust
  let exe = std::env::current_exe().ok()?;
  let profile_dir = exe.parent()?;
  let profile = match profile_dir.file_name()?.to_str()? {
      "release" => BuildProfile::Release,
      "debug" => BuildProfile::Debug,
      _ => return None,
  };
  ```
- **`RigBuild::is_harness_stale()` omits `crates/codebox-cli/src/daemon.rs`** — `crates/codebox-cli/src/tui.rs:1330-1350`: only checks root `Cargo.toml` and `codebox-guardrails`, `codebox-cxx`, `codebox-runtime`, `codebox-rig-adapter`.
- **Re-exec path** — `crates/codebox-cli/src/main.rs:883-900` (`reopen_attached_tui`).

### Runtime artifacts observed on 2026-12-07

Inspected `$TMPDIR/codebox-rig/` (`/var/folders/cz/p5bznc_d4jl_l5nh7nj929p80000gn/T/codebox-rig`) after the failed hot-reload test while implementing `/zoom`:

- `Dec 7 10:49:54 2026` — `d-ig-repl-1796658594-46368.sock` and `daemon-codebox-rig-repl-1796658594.log` (0 bytes).
- `Dec 7 11:14:47 2026` — `ui-draft-codebox-rig-repl-1796658594.json` (157 bytes), still unconsumed on disk:
  ```json
  {"input":"","cursor_byte":0,"scroll_offset":2,"auto_scroll":true,"hot_reload_enabled":true,"reload_notice":"⚡ Hot-reloaded TUI (daemon session preserved)"}
  ```
- `Dec 7 11:15:25 2026` — `crates/codebox-cli/src/tui.rs` last modified (contains `TerminalZoom`, `parse_zoom_command`, `apply_terminal_zoom`, `/zoom` completions and bindings).
- `Dec 7 11:15:34 2026` — `d-ig-repl-1796660134-99574.sock` and `daemon-codebox-rig-repl-1796660134.log` (0 bytes).

Because `UiDraftState::load_and_remove` deletes the draft file immediately after `DaemonClient::connect` succeeds, the surviving `11:14:47` draft file is consistent with the re-exec'd TUI blocking in `DaemonClient::connect` while the daemon held `session_arc.lock().await`.

## What would settle it

1. **Reproduce the mid-turn reattach block (plus idle control):** Add an async test in `crates/codebox-cli/src/daemon.rs` that starts `run_daemon`, holds `session.lock().await` (simulating an in-flight `s.send(&prompt)` turn), and calls `DaemonClient::connect(&sock_path)` with a short timeout (e.g., 500ms). Confirm it times out while `session` is locked and succeeds immediately in the idle control case.
2. **Validate the symlink and startup-staleness paths:**
   - Test `RigBuild::locate()` behavior when `current_exe` is resolved through a symlink vs. directly from `target/{debug,release}/codebox-rig`.
   - Test launching `codebox-rig` when `crates/codebox-cli/src/tui.rs` mtime is newer than the binary mtime with `hot_reload_enabled == true`, and confirm whether an automatic rebuild triggers.
3. **Validate the fix:**
   - Cache `session_id: String` and `last_status: SessionStatusSnapshot` in `DaemonSharedState` (updated on startup and whenever status changes) so `accept_handle` builds `DaemonSnapshot` from `accept_state.lock().await` alone—without locking `accept_session`—and move snapshot construction inside the per-connection `tokio::spawn`.
   - Canonicalize `exe` in `RigBuild::locate()`, handle startup staleness when `hot_reload_enabled` is true, add a short mtime debounce (~400ms) before spawning `cargo build`, include `crates/codebox-cli/src/daemon.rs` in `is_harness_stale()`, and add a connect timeout + stderr notice on reattach failure.
   - Re-run the new mid-turn reattach test, `cargo test -p codebox-cli`, and a live hot-reload check (preferring `target/debug/codebox-rig` for fast iteration) confirming the TUI swaps cleanly mid-turn and consumes `ui-draft-*.json`.

## Decisions for the owner

- Once the `accept_session` mutex deadlock is removed, should automatic hot-reload swap live during an active agent turn, or defer until the turn completes (with a header notice that a reload is ready)? *Built as: defer.* The watcher waits for the turn to end, and a finished build swaps in only when no turn runs. To swap mid-turn instead, drop the `busy_label` conditions in `run_tui_client`.
- When iterating on `crates/codebox-cli`, should `RigBuild::run()` continue matching the running binary's profile (`debug` vs `release`), or should a dev flag/workflow standardize on `target/debug/codebox-rig` for faster rebuilds?
