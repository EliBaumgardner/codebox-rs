> **Archived Plan — Previously Completed Refactor (Phases 1–3 Completed 2026-12-05).**
> For the current living system architecture, see [`../ARCHITECTURE.md`](../ARCHITECTURE.md).
> For ongoing evaluation methodology and future directions, see [`../EVALUATION_AND_TRAINING.md`](../EVALUATION_AND_TRAINING.md) and [`../FUTURE_AVENUES.md`](../FUTURE_AVENUES.md).
> Phase 4 (legacy retirement) is intentionally deferred to keep the legacy CodeBox hook setup intact for comparison and backup.

# CodeBox Migration to Rust — Architecture & Implementation Plan

- **Last Updated:** 2026-12-05
- **Status:** Phases 1–3 Live & Verified (`/Users/elibaumgardner/Documents/GitHub/codebox-rs/target/release/codebox-rig` built with `rustc 1.100.1`; 12/12 unit tests + `cargo xtask check-boundaries` passing; 12 locked `SequenceTree` Harbor tasks in `eval-train/`; legacy `CodeBox` hooks kept intact and switchable via `CODEBOX_ENGINE=legacy|rust|pydantic`)
- **Companion Documents:** `context.md`, `evaluation-and-training-plan.md`
- **Visual Reference:** `visual aids/architecture-docs.pdf` (clickable 8-page reference; rebuild via `visual aids/build-pdf.sh`)

## 1. Document Maintenance Procedures

1. **Keep synced with `context.md`, `evaluation-and-training-plan.md`, and `visual aids/build-pdf.py`.** Whenever architecture, crate pins, decisions, or phase status change, update all four in place and run `visual aids/build-pdf.sh`.
2. **Audit live code and crates before coding.** Before scaffolding `codebox-rs/` or touching `CodeBox`, verify live `HEAD` and current crates.io versions for `rig`, `rig-harness`, `rig-typesafeai`, `rig-cassette`, and `graph-flow`.
3. **Measure every phase.** Record Phase 2 sealed held-out `SequenceTree` Harbor + Inspect AI metrics directly in Section 6 before executing Phase 4 retirement.

## 2. Conceptual Design: Four Separated Layers + Policy-vs-Mechanism Control

The Rust architecture eliminates Claude Code's outside-in 5-hook inversion, the Node.js policy-tree runtime's IPC overhead, and `CodeBox/treeval/`'s generic eval plumbing while gaining compile-time trait safety, deterministic YAML cassette replay (`rig-cassette`), Bevy-plugin modularity (`rig-ecs`), native `tree-sitter-cpp` speed, and black-box compatibility with Harbor, Inspect AI, GEPA, and TRL.

### Layer 1 — Rust Agent Harness (`crates/codebox-rig-adapter/` + `crates/codebox-guardrails/`)
- **Pre-1.0 Rig Adapter Fence (`codebox-rig-adapter`):** Wraps `rig-core`, `rig-agent`, `rig-harness`, `rig-ecs`, `rig-tools`, `rig-basics`, `rig-tui`, `rig-cassette`, and `rig-rmcp`. Enforced by `cargo xtask check-boundaries` (parsing `cargo metadata`) so zero other workspace crates import `rig-harness`, `rig-ecs`, or `rig-tui` internals.
- **Unified `TurnPolicy` Enforcement:** Translates Layer 2's `TurnProfile` into `rig-agent`'s `TurnPolicy` (executable tools, tool choice, output tool) plus Bevy plugin hooks before every model turn. Strips AST/refactor tools on basic chat turns and strips write tools in read-only phases.
- **Pure-Rust Guardrails (`codebox-guardrails`):** Zero `rig` dependencies. Evaluates tool calls into `GuardVerdict` (`Allow`, `RetryWithFeedback`, or `Block`):
  - *Moved-Block Check:* Detects newly added C++ member definitions containing `>=5` consecutive existing non-trivial lines and redirects to `refactor_encap`.
  - *Orphaned-Caller Check:* Queries `LanguageBackend::scopes_declaring` / caller lookup before removing non-virtual definitions and redirects to `refactor_decap`.
  - *Symmetric `Tests/` Delegation Guard:* Primary agent is blocked on delegate-owned source files but never blocked on `Tests/`; delegate agent is always blocked on `Tests/`.
  - *In-Memory `TurnDiffTracker`:* Uses the `similar` crate to track pre/post file contents per turn, emitting exact touched/added line maps with zero `/tmp` sidecar files.
- **Deterministic Offline Testing (`rig-cassette` + `test-utils`):** Records real provider interactions as YAML cassettes and replays them offline in `cargo test` alongside `MockError::Stalled` and crash-recovery assertions.
- **Headless Trace Contract (`codebox-cli`):** Exposes both interactive Bevy TUI (`codebox-rig`) and headless `codebox-rig -p "<prompt>" --json --trace-out <path>` emitting canonical `RunTrace` / Harbor ATIF JSONL + OpenTelemetry GenAI spans.

### Layer 2 — Rust Agent Runtime (`crates/codebox-runtime/`)
- **Typed `TurnProfile` + Monotonic `SessionToolRatchet`:** Classifies prompts into `TurnProfile(mode, active_backend, tool_tier, subagent_route, active_guardrails)`. Interactive sessions apply an append-only `SessionToolRatchet` so follow-up chat turns never downgrade tool schemas and bust KV prompt caches, while guardrails and lazy `clangd` still toggle per turn.
- **Native Decision Models (`rig-typesafeai`):** Replaces the Node.js policy-tree runtime (`default_policy`, `inquiry_route`, batch unit triage) natively in Rust using `rig-typesafeai` (TypeSafe Jev). Batch triage enforces per-field confidence floors plus minimum headroom (`score[k] - floor[k]`) with no silent fallback inside batch workers.
- **Typed Read-Only Subagent Runtime (`InquiryResult`, `AnalysisResult`, `PositionSpec`):**
  - Preserves `CodeBox`'s epistemic discipline: collection-only `inquiry` (`near_misses`, `blind_spots`, `commands_run`), independent `analyst` (`judgement` backed by claim indices + `alternatives`), and `BlindPositionLedger` (validating orchestrator `PositionSpec` quotes against disk before spawning `analyst` and withholding `position` from the child prompt).
  - Physical read-only toolset (`ReadOnlyFsTools`) + in-turn disk quote verification (`verify_claims_on_disk`) returning structured retry feedback while files stay in KV cache.
  - Parallel multi-folder `inquiry` fan-out via `tokio::task::JoinSet` with bounded concurrency.
- **Outer Workflow Engine (`graph-flow` with `default-features = false`):**
  - Drives dependent multi-hop trees and the coarse 5-stage outer workflow (`Analyze -> Review -> Second Opinion [fresh] -> Propose -> WaitingForInput [JSON Pause] -> Implement -> Verify`).
  - Disables `graph-flow`'s `postgres` and `rig` features to avoid both database server dependencies and `rig-core` version skew; implements local `JsonFileSessionStorage` / `SqliteSessionStorage` checkpointing `.codebox/workflows/<run_id>.json` with optimistic-locking `SessionConflict`, `with_task_timeout`, and `with_max_execution_steps`.

### Layer 3 — Pluggable `LanguageBackend` (`crates/codebox-cxx/`)
- **4-Method Async Trait (`enclosing_symbol`, `scopes_declaring`, `verify_build_and_gates`, `refactor_tools`):** Keeps zero C++ coupling in harness, runtime, or eval layers.
- **Phase 1 — `SubprocessCodeBoxBackend`:** Wraps the existing 22 `CodeBox/refactor/` CLIs and `bin/design-rules.sh` + `bin/readability.sh` (with `--touched-lines`) behind `LanguageBackend` so Phase 1 ships immediately.
- **Phase 3 — `NativeCxxBackend`:** Replaces hot-path Python/bash/awk scanners with native Rust `tree-sitter` + `tree-sitter-cpp` + `rayon` parallel scanning, a persistent async JSON-RPC `clangd` LSP client, and `clang-sys` for exact Clang AST checks (`smell`, `encap`, `decap`, `replace`), verified 1-for-1 against `CodeBox`'s existing `pytest` fixtures.
- **`PythonAstBackend` (`tree-sitter-python` + `ruff` + `pytest`):** Ships in Phase 1 to prove language-agnosticism.

### Layer 4 — Evaluation, Evolution & Model Training (`eval-train/` over `RunTrace`/ATIF)
- Full engineering details live in `evaluation-and-training-plan.md`.
- Decoupled from the Rust binary via black-box CLI + `RunTrace`/ATIF JSONL so **Harbor**, **Inspect AI**, **GEPA / `gepars`**, **RRSI**, and **TRL `AsyncGRPOTrainer` + `OpenEnv`** grade and train uniformly across Rust, Claude Code, Pi, and Python arms.

## 3. Causal Mechanism Mapping

| Legacy Debt | Final Rust + Training Mechanism | Debt Eliminated |
| :--- | :--- | :--- |
| Static always-on 5-hook shell layer (`hooks.json`) | Layer 2 `TurnProfile` (`rig-typesafeai`) + `SessionToolRatchet` enforced by `rig-agent::TurnPolicy` & Bevy plugins. | Zero outside-in hook inversion; zero AST schema bloat on basic chat turns. |
| `CodeBox/bin/delegate-gate.py` & `refactor-gate.sh` | Pure-Rust `codebox-guardrails` (`GuardVerdict` + in-memory `TurnDiffTracker`) wired into pre-tool Bevy hook. | Zero bash/jq/regex startup overhead; compile-time typed tool interception. |
| Node.js flow runtime + `turn-scope.sh` (`/tmp` files) | In-memory `TurnDiffTracker` (`similar`), `rig-memory`, and `graph-flow` local JSON/SQLite checkpoints. | Zero `/tmp` sidecar files or `Source/` directory copies. |
| Node.js/TS policy-tree runtime + MCP bridge | Native `rig-typesafeai` + `graph-flow` in a single Rust binary. | Eliminates Node.js runtime, IPC, and MCP bridge overhead; Electron canvas optional offline tool only. |
| Fragile LLM harness testing | `rig-cassette` YAML HTTP replay + `test-utils` (`MockError::Stalled`) in `cargo test`. | Millisecond, deterministic, zero-token CI tests for hooks, retries, and compaction. |
| `CodeBox/refactor/` Python GIL / subprocess overhead | Phased `LanguageBackend`: Phase 1 `SubprocessCodeBoxBackend` -> Phase 3 native Rust `tree-sitter-cpp` + `rayon` + `clangd`. | Eliminates Python FFI/GIL bottlenecks and bash/awk gate scripts while preserving parity. |
| `CodeBox/treeval/` (~215 KB) + manual prompt tweaking | **Harbor** + **Inspect AI** over `RunTrace`/ATIF + **GEPA** (`gepars`) + **RRSI** + **TRL AsyncGRPO** Harness Adapters. | Retires ~160 KB of bespoke eval plumbing; upgrades to closed-loop verifiable optimization. |

## 4. Verified External References (Checked 2026-12-05)

- **Rig (`0xPlaygrounds/rig`, v0.45–0.47+, MSRV Rust `1.97.1`):** `rig-core`, `rig-agent`, `rig-harness`, `rig-ecs`, `rig-tools`, `rig-basics`, `rig-tui`, `rig-cassette`, `rig-rmcp`, `rig-typesafeai` (`TurnPolicy`, `MockError::Stalled`, Bevy-plugin architecture).
- **Graph-Flow (`a-agmon/rs-graph-llm`, v0.8+):** `GraphBuilder`, `Task`, `Context`, `NextAction`, `WaitingForInput`, `SessionConflict`, `default-features = false`.
- **Evaluation, Evolution & RL Training:** See `evaluation-and-training-plan.md` for dated primary URLs covering **Harbor**, **Inspect AI**, **Promptfoo**, **GEPA / `gepars`**, **RRSI / Meta-Harness**, **TRL `AsyncGRPOTrainer` + `OpenEnv` Harness Adapters**, **HPO (`arXiv:2610.22791`)**, and **SWE-Critix (`arXiv:2610.13356`)**.

## 5. Cargo Workspace Layout (`codebox-rs/`) & Switchability Contract

- `crates/codebox-runtime/` — Layer 2: `TurnProfile`, `SessionToolRatchet`, typed subagents, `rig-typesafeai`, `graph-flow`.
- `crates/codebox-guardrails/` — Layer 1 (pure): `GuardVerdict`, moved-block, orphaned-caller, `Tests/` guard, `TurnDiffTracker`.
- `crates/codebox-cxx/` — Layer 3: `LanguageBackend` trait, `SubprocessCodeBoxBackend` (Phase 1), `NativeCxxBackend` (Phase 3), `PythonAstBackend`.
- `crates/codebox-rig-adapter/` — Layer 1 (fenced): ONLY crate importing `rig-harness`, `rig-ecs`, `rig-tui`, `rig-tools`, plus `rig-cassette` tests.
- `crates/codebox-cli/` — Binary `codebox-rig` (TUI, headless `-p --json --trace-out`, `CODEBOX_ENGINE=legacy|rust|pydantic`).
- `xtask/` — `cargo xtask check-boundaries` CI Cargo metadata lint.
- `eval-train/` — Decoupled Python `uv` project: `harbor_tasks/sequencetree/{evolve,val,heldout}`, `agents/codebox_rig_agent.py`, `gepa_optimize.py`, `rrsi_loop.py`, `train_harness_adapter.py`.

### Engine Switchability Contract (Zero Disruption to Legacy)
- **Legacy (`CODEBOX_ENGINE=legacy`, default until Phase 4):** Existing `claude` + `CodeBox` 5-hook layer + policy-tree MCP/CLI + `CodeBox/treeval/` remains 100% untouched.
- **Rust (`CODEBOX_ENGINE=rust` or direct `codebox-rig`):** Runs the native Rust Bevy TUI or headless CLI.
- **Pydantic Comparison Arm (`CODEBOX_ENGINE=pydantic`):** The Pydantic prototype stays intact as a benchmark arm in Harbor/Inspect.

## 6. Concrete Phase 0–4 Implementation Roadmap

### Phase 0: Architecture & Harbor Task Specification (Complete)
- Finalize `context.md`, `rust-integration-analysis.md`, `evaluation-and-training-plan.md`, and `visual aids/architecture-docs.pdf`.
- Verify local Rust `>=1.97.1` toolchain, Docker, and `SequenceTree` CMake/Catch2 container build requirements.

### Phase 1: Vertical Spike (`codebox-rs/` + `rig-cassette` + First Harbor Tasks)
1. **Non-breaking `CodeBox` hygiene:** Add `--touched-lines <file>` and `CODEBOX_PROJECT_DIR` precedence to `CodeBox/lib/gates.sh`, `bin/design-rules.sh`, and `bin/readability.sh`.
2. **Scaffold `codebox-rs/` workspace:** Implement all 5 crates + `xtask/check-boundaries`.
3. **Deterministic Test Gate (`cargo test`):** Commit `rig-cassette` YAML fixtures covering chat routing, read-only `inquiry`/`analyst` quote-repair retries, moved-block guardrail rejection, `MockError::Stalled` recovery, and `graph-flow` `WaitingForInput` pause/resume.
4. **Harbor Smoke Gate:** Author 3 starter `SequenceTree` Harbor tasks (`harbor tasks test --solution` passing) and verify `codebox-rig -p ... --json` emits valid `RunTrace`/ATIF output.

### Phase 2: Empirical Multi-Arm Benchmark & GEPA/RRSI Optimization
1. Expand `SequenceTree` Harbor suite to 12–18 locked tasks split strictly into **Evolve (6–8)**, **Val/Pareto (3–5)**, and **Sealed Held-Out (3–5)**.
2. Run paired multi-repeat benchmarks (`>=3` repeats, Inspect AI standard errors) across **Arm A (Claude Code + hooks)**, **Arm B (Pi / Pydantic reference)**, and **Arm C (`codebox-rig`)**.
3. Run bounded **GEPA** optimization on `TurnProfile` + `inquiry`/`analyst` prompts (evolve + val only) and **RRSI** on harness middleware; verify gains on the sealed held-out set.

### Phase 3: Native Rust `codebox-cxx` Migration & Local Model Harness Adapters
1. Port hot-path `CodeBox/refactor/` read/gate/AST operations into `NativeCxxBackend` (`tree-sitter-cpp` + `rayon` + async `clangd` LSP + `clang-sys`), gating cutover on 100% behavioral parity with `CodeBox/refactor/tests` and `bin/tests`.
2. Optional local-model specialization: run **TRL `AsyncGRPOTrainer` + `OpenEnv` + `Harbor`** on cloud GPU burst to train a **Harness Adapter LoRA** for local `llama.cpp` (GGUF), measuring pass@1 and token reduction on the sealed held-out set.

### Phase 4: Legacy Debt Retirement (Only After Sealed Held-Out Gate Passes)
1. Retire legacy Claude Code hook glue and flow configs in `CodeBox/`.
2. Dissolve the Node.js policy-tree runtime (keeping Electron visual canvas strictly as an optional offline tool).
3. Retire legacy `CodeBox/treeval/` (~160 KB generic plumbing) once all regression suites live in `eval-train/harbor_tasks/` and Inspect AI.
