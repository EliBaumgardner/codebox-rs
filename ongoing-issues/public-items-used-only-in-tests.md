# Public items that nothing outside tests uses

- **Status:** Open. Each item is checked against the migration plan, not handed to the owner. `ClangdClient` is the plan's `clangd` LSP client (`rust-integration-analysis.md:43`) and is wired by the orphaned-caller fix. An item the plan does not name, with no caller, is removed.
- **Priority:** P3. Dead surface: it reads as working machinery but nothing reaches it.
- **Confidence:** Verified (collected by an inquiry worker over every `pub` item; each item below re-checked by search)
- **Found:** 2026-12-07, at `c149f0d` plus uncommitted working-tree changes

## How the set was gathered

The inquiry scanned 366 `pub` declarations in `crates/*/src` and `xtask/src` and ran `rg -n -w --glob '!target/**' <name> crates xtask` for each. Names shared by several items (`new`, `check`, `from_env`, `for_project` and 11 others) cannot be told apart by a text search and were not judged; a symbol-aware search would be needed for them.

## No use outside tests (re-checked)

| Item | Declared | Hits besides the declaration |
|---|---|---|
| `GuardVerdict::is_block` | `crates/codebox-guardrails/src/lib.rs:53` | tests only (6) |
| `TurnDiffTracker::export_touched_lines_file` | `crates/codebox-guardrails/src/lib.rs:149` | tests only (1) |
| `CassetteEffectLogger::for_session` | `crates/codebox-rig-adapter/src/cassette.rs:149` | none |
| `InteractiveSession::total_session_tokens` | `crates/codebox-rig-adapter/src/lib.rs:751` | tests only (1) |
| `SessionStoreConfig::dropbox_eval_artifacts_dir` | `crates/codebox-rig-adapter/src/session_store.rs:77` | none |
| `SessionStoreConfig::dropbox_training_dir` | `crates/codebox-rig-adapter/src/session_store.rs:81` | none |
| `ClangdClient` (and its methods, `LspLocation`) | `crates/codebox-cxx/src/clangd_lsp.rs:20` | only its own `impl` and the module line `crates/codebox-cxx/src/lib.rs:362` |
| `AnalysisResult` | `crates/codebox-runtime/src/subagents.rs:23` | a doc comment and a re-export in `crates/codebox-runtime/src/lib.rs` |
| `ClaudeCliDriver` | `crates/codebox-rig-adapter/src/claude_cli.rs:66` | its own `impl` blocks, a re-export and one test (`claude_cli.rs:648`) |

## Notes

- `HarnessRunner::classify_for_project` was on this list: the 2026-12-07 wiring change left it with no caller, and it was removed the same day.
- `PythonAstBackend` is not in this list: it is used by the CLI `gates` command (`crates/codebox-cli/src/main.rs`), though not by the agent loop.
