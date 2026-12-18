# `codebox-rs` — Future Avenues & Research Discussion Log

- **Last Updated:** 2026-12-05
- **Purpose:** Living scratchpad for exploring possible future directions, open architectural questions, and research ideas discussed across sessions—kept separate from [`ARCHITECTURE.md`](ARCHITECTURE.md) (what is currently built) and [`archive/IMPLEMENTATION_PLAN_COMPLETED.md`](archive/IMPLEMENTATION_PLAN_COMPLETED.md) (the plan). Open problems with what is built are in [`../ongoing-issues/README.md`](../ongoing-issues/README.md); [`../AGENT_PROCEDURES.md`](../AGENT_PROCEDURES.md), *Documents*, maps every document.

## 1. Active Open Avenues

### A. Real Historical `SequenceTree` Commit-Replay & `SWE-Maintain` Episodes
- **Idea:** Mine 6–12 real historical bug-fix and architectural-refactor commits from `SequenceTree`'s git history using `run_eval.py scaffold-replay` and `scaffold-excision`, plus 2–3 chained `SWE-Maintain` Task A -> Task B episodes (`PairedHistoryCarrySpec`) to measure architectural debt objectively rather than relying on audit speed alone.
- **Prerequisite:** Install `uv` and Docker on macOS (or run Harbor containers on Ubuntu Linux / cloud burst) so `harbor tasks test --solution` executes Catch2 + `-fsanitize=realtime` inside isolated containers.

### B. Full Interactive Bevy TUI & Live `rig-typesafeai` Wiring
- **Status 2026-12-07:** no longer only an idea. The plan puts the loop on these crates, the owner directed the move, and the inventory and order of work are in [`../ongoing-issues/loop-hand-written-where-rig-provides.md`](../ongoing-issues/loop-hand-written-where-rig-provides.md). The `typesafeai` half is done: the trees' Jev calls go through `rig-typesafeai`.
- **Idea:** Enable `codebox-rig-adapter`'s optional `tui` feature (`rig-ecs`, `rig-harness`, `rig-tools`, `rig-basics`, `rig-tui`, `rig-rmcp`) and `codebox-runtime`'s `typesafeai` feature (`rig-typesafeai 0.47`) to move from heuristic `TurnProfile` classification + headless CLI to a full interactive Rust coding TUI with typed judgment models.
- **Note on Subscription vs. API:** Avoid nesting the \$20/mo `claude` CLI inside `codebox-rig` for editing tasks (double-harnessing creates conflicting tool/compaction loops). Use direct HTTP API keys (`rig-core`) or a local `llama.cpp` server endpoint.

### C. Native C++ AST Parity (`clang-sys` + Persistent `clangd` Daemon)
- **Idea:** Expand `crates/codebox-cxx/src/native_cxx.rs` beyond `tree-sitter-cpp` syntax checks (`inline`, ternary, comments, `>80`-line functions, reopened access sections) to cover `CodeBox`'s semantic Clang AST checks (`refactor.smell` wrappers/accessors/raw pointers, `refactor.encap`, `refactor.decap`) via `clang-sys` + `clangd_lsp.rs`, gated on 100% parity against `CodeBox/refactor/tests`.

### D. 25-Task Adaptive Testing (CAT) & C++ Mutation Oracles
- **Idea:** Once we have a pool of `SequenceTree` Harbor tasks, fit full Explanatory IRT item-difficulty parameters (`arXiv:2611.41619`) so routine model/harness comparisons only need ~25 adaptively chosen tasks (`r = 0.98`) instead of running the full suite.
- **C++ Mutation & PBT:** Integrate Catch2 generators / RapidCheck property-based tests and a lightweight C++ mutant seeder (`arXiv:2611.21797`) into `tests/test.sh` so passing patches are verified against behavioral invariants rather than example unit tests alone.

### E. Loop 4 — Local `llama.cpp` Harness Adapter LoRA (RLVR)
- **Idea:** After Loop 3 (GEPA + RRSI) stabilizes on `SequenceTree`, run `TRL HarnessAsyncGRPOTrainer` + `OpenEnv` + `Harbor` on cloud GPU burst (Modal / HF Jobs) to train a compact LoRA adapter specialized to `codebox-rig`'s exact tools and edit discipline, then export to GGUF for local `llama.cpp` inference (targeting 12GB–36GB VRAM).

### F. Phase 4 Legacy Retirement Gate (Intentionally Deferred)
- **Owner Directive (2026-12-05):** Keep the legacy CodeBox hook setup and the Pydantic prototype completely intact as backup and comparison arms until `codebox-rig` demonstrates statistically significant gains (`pass^k`, `SWE-Maintain` maintenance ratio, and latency/token efficiency) on the **sealed held-out** `SequenceTree` Harbor split.

## 2. Discussion & Experiment Log

- **2026-12-05 — Initial Rust Migration & Live `agy` A/B Benchmarks:** Completed Phases 1–3 in `codebox-rs/`; verified `1.62x` gate-scan speedup (`64.94 ms` vs `104.99 ms`) and `2.05x–2.09x` end-to-end audit speedup (`56.04s` vs `114.96s`) on `Gemini 4 Hydrogen (Low)` with `100%` citation validity and `100%` GT recall.
- **2026-12-05 — Pivot to 5-Pillar Objective Evaluation:** Recognized that audit speed + quote grounding only measure Level 1 harness mechanics. Upgraded `eval-train/eval_suite/` and `docs/EVALUATION_AND_TRAINING.md` to support Explanatory IRT, `pass^k`, `SWE-Maintain` paired history-carry, `FeatureBench` feature excision, C++ mutation/PBT oracles, structural coupling checks, and blind pairwise Elo.
