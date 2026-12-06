# `codebox-rs` — Post-Implementation Architectural Overview (Living Document)

- **Last Updated:** 2026-12-05
- **Status:** Live & Compiled (`rustc 1.100.1`, Rust 2024 edition; 12/12 Rust unit tests + `cargo xtask check-boundaries` + 5/5 `eval_suite` unit tests passing)
- **Visual Reference:** [`visual-aids/architecture-docs.pdf`](visual-aids/architecture-docs.pdf) (rebuilt via `visual-aids/build-pdf.sh`)
- **Historical Plan:** [`archive/IMPLEMENTATION_PLAN_COMPLETED.md`](archive/IMPLEMENTATION_PLAN_COMPLETED.md) *(previously completed refactor)*
- **Companion Docs:** [`EVALUATION_AND_TRAINING.md`](EVALUATION_AND_TRAINING.md) | [`FUTURE_AVENUES.md`](FUTURE_AVENUES.md)

> **Maintenance Rule:** Update this file in place whenever crates, tool boundaries, CLI flags, backends, or evaluation pipelines change. Keep speculative ideas and unimplemented discussions in [`FUTURE_AVENUES.md`](FUTURE_AVENUES.md).

## 1. System Topology (Four Separated Layers)

`codebox-rs` separates execution **mechanism**, agent **policy**, language **backends**, and **evaluation/training** across six Cargo workspace crates plus a decoupled Python `eval-train/` suite:

| Layer | Location | Responsibility | Boundary Rule |
| :--- | :--- | :--- | :--- |
| **Layer 1A — Pure Guardrails** | `crates/codebox-guardrails/` | `GuardVerdict` (`Allow`, `RetryWithFeedback`, `Block`), in-memory `TurnDiffTracker` (`similar 3.1.2` + RAII `--touched-lines` temp file), `MovedBlockCheck`, `OrphanedCallerCheck`, symmetric `TestsDelegationGuard` | **Zero** `rig-*` dependencies |
| **Layer 1B — Fenced Rig Adapter** | `crates/codebox-rig-adapter/` | Isolates all pre-1.0 [`rig 0.47`](https://crates.io/crates/rig) crates (`rig-core`, `rig-agent`, optional `tui`/`cassette` features); harness-owned `foundation_tool_definitions` (`list_dir`, `find_files` + Spotlight `mdfind`, `read_file`, `search_files`, `change_directory`), role-scoped effectful tools (`edit_file`, `run_shell`), project-conditional C++ backend tools (`run_gates`, `refactor_tool`), `TurnPolicyBridge`, `RunTraceWriter` (ATIF-compatible JSONL), `HarnessRunner`, `InteractiveSession` | **Only** crate allowed to import `rig-harness`, `rig-ecs`, `rig-tui`, `rig-tools`, `rig-basics`, `rig-cassette`, `rig-rmcp` (enforced by `cargo xtask check-boundaries`) |
| **Layer 2 — Policy Runtime** | `crates/codebox-runtime/` | `TurnProfile` + explicit `PermissionMode` (`ReadOnly` \| `WorkspaceWrite`), `BatchTriageEvaluator` (per-field confidence floors + headroom), `InquiryResult`/`AnalysisResult`/`BlindPositionLedger` with `verify_claims_on_disk`, `JsonFileSessionStorage` (optimistic locking), 5-stage outer workflow on `graph-flow 0.8.1` (`default-features = false`) | Zero Postgres dependency; zero `rig-harness`/`rig-ecs` deps |
| **Layer 3 — Pluggable Backends** | `crates/codebox-cxx/` | `LanguageBackend` async trait (`enclosing_symbol`, `scopes_declaring`, `verify_build_and_gates`, `refactor_tools`): `SubprocessCodeBoxBackend` (21 `CodeBox/refactor/*` CLIs + `design-rules.sh`/`readability.sh --touched-lines`), `NativeCxxBackend` (`tree-sitter 0.27.2` + `tree-sitter-cpp 0.23.4` + `rayon 1.12.0`, repo-relative paths), `clangd_lsp` (async JSON-RPC 2.0 client), `PythonAstBackend` | Language-agnostic trait boundary |
| **CLI Binary & Linter** | `crates/codebox-cli/`, `xtask/` | `target/release/codebox-rig` (`-p --json --mode readonly\|write --trace-out`, interactive TUI/REPL with `/cd`, `/mode`, `/provider`, `/gates`, `benchmark`, `engine`) and `cargo xtask check-boundaries` | Single compiled binary; zero embedded Python |
| **Layer 4 — Eval & Evolution** | `eval-train/` | Decoupled 5-pillar scientific evaluation suite (`run_eval.py`, `eval_suite/{functional,architecture,tool_surface,capsules,mutation_oracle}.py`, `ab_compare_flash.py`, `agents/codebox_rig_agent.py`, `gepa_optimize.py`, `rrsi_loop.py`, 12 locked `SequenceTree` Harbor tasks) + host-side `scripts/eval-watcher.sh` | Black-box CLI + `RunTrace`/ATIF JSONL contract |

## 2. Engine Switchability & Coexistence Contract

The legacy CodeBox hook setup and the Pydantic prototype remain 100% intact for backup and side-by-side comparison via `scripts/codebox-switch.sh`:
- `CODEBOX_ENGINE=legacy` (default): runs `claude` + existing 5-hook `CodeBox` layer.
- `CODEBOX_ENGINE=rust`: dispatches directly to `target/release/codebox-rig`.
- `CODEBOX_ENGINE=pydantic`: dispatches to the archived Pydantic prototype arm.

Non-breaking `CodeBox` hygiene applied in place: `CodeBox/lib/gates.sh` honors `CODEBOX_PROJECT_DIR` over `CLAUDE_PROJECT_DIR`, and `CodeBox/bin/design-rules.sh` + `bin/readability.sh` accept `--touched-lines <file>`.

## 3. Verified Live Baselines (2026-12-05 on `SequenceTree`)

- **Gate Scan Speed (`codebox-rig benchmark`):** Native Rust `tree-sitter-cpp` + `rayon` scanned `SequenceTree` in **`64.94 ms`** vs **`104.99 ms`** for legacy subprocess `CodeBox` gate scripts (**`1.62x`** faster).
- **End-to-End Audit Latency (`Gemini 4 Hydrogen (Low)` via `agy`, 3 `SequenceTree` tasks):**
  - Run 1: `55.72s` (`with_codebox_rig`) vs `116.55s` (`without_harness`) = **`2.09x` faster** (`3/3` GT recall).
  - Run 2 (after repo-relative path normalization): `56.04s` vs `114.96s` = **`2.05x` faster (`-51.3%`)**, **`3/3` (100%) valid citations**, **`3/3` (100%) GT recall**.
- **Structural Baseline (`run_eval.py structural` on `SequenceTree HEAD~1..HEAD`):** `52` files touched, `+1893/-1602` LOC, `45` new includes, **`0` cross-layer `#include` violations**.

## 4. Verification Commands

```bash
cd /Users/elibaumgardner/Documents/GitHub/codebox-rs
cargo xtask check-boundaries
cargo test --workspace
cargo build --release --bin codebox-rig
cd eval-train && PYTHONPATH=. python3 -m unittest discover -s tests -v
```
