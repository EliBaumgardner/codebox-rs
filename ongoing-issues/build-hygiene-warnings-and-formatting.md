# CLI clippy warnings and formatting drift

- **Status:** Open, owner question: the remaining items are in `crates/codebox-cli/src/main.rs`, `tui.rs` and `daemon.rs`, which hold another agent session's uncommitted work (last touched 2026-12-07 10:33-11:15); fixing them, or reformatting, would mix new edits into that diff, so it waits on the owner's say-so.
- **Priority:** P3. No wrong behaviour; each warning hides new ones, and formatting is not checked anywhere.
- **Confidence:** Verified (cargo output)
- **Found:** 2026-12-07, at `c149f0d` plus uncommitted working-tree changes

## Clippy: 16 warnings in `crates/codebox-cli`

- `cargo clippy -p codebox-cli --all-targets --message-format=short` reports 16 warnings in `daemon.rs`, `main.rs` and `tui.rs` (collapsible `if`s, unneeded `return`s, `sort_by_key`, two large enum variants, an empty format string, an indexed loop, identical `if` blocks).
- The library crates report none: `cargo clippy -p codebox-guardrails -p codebox-runtime -p codebox-cxx -p codebox-rig-adapter --all-targets` is clean.

## Formatting

- No `rustfmt.toml`, no `.github/` and no other CI in the repository.
- **Measured:** `cargo fmt --all -- --check` in a worktree of `c149f0d` reported 21 of the 23 tracked `.rs` files.

## Fixed on 2026-12-07 (was part of this issue)

- Unused dependencies removed: `rusqlite` (workspace), `rig-agent` (adapter and workspace), `codebox-cxx` (runtime and the workspace entry no crate used), `tracing` (cxx), `serde_json` (guardrails). Every crate now inherits `license` from the workspace. `cargo build --workspace` reports no manifest warnings.
- The 4 clippy warnings in `codebox-rig-adapter` (`cli_driver.rs`, `compaction.rs`, `session_store.rs`) were collapsed with no change in behaviour. A single `cargo clippy --workspace` run had not shown them, which is why `AGENT_PROCEDURES.md` says to run clippy per package.
