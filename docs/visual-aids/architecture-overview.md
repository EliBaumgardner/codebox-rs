# Rust Agent Architecture & Training Stack — Visual Overview

- **Last Updated:** 2026-12-05
- **Parent Documents:** `../context.md`, `../rust-integration-analysis.md`, `../evaluation-and-training-plan.md`
- **Interactive Reference:** `architecture-docs.pdf` (8-page clickable Swiss-editorial PDF; rebuild via `./build-pdf.sh`)

## Four-Layer System Hierarchy

Control flows top-down with a strict **Policy vs. Mechanism** contract between Layers 2 and 1, and a **Black-Box `RunTrace`/ATIF** boundary between Layers 1–3 (Rust) and Layer 4 (Evaluation, Evolution & RL Training):

1. **Layer 1 — Rust Agent Harness (`codebox-rig-adapter` + `codebox-guardrails`):** Runs the Bevy-plugin coding loop (`rig-ecs`, `rig-harness`, `rig-tools`, `rig-basics`, `rig-tui`), enforces Layer 2's `TurnProfile` via `rig-agent::TurnPolicy`, runs zero-dependency pure-Rust guardrails (`GuardVerdict` + in-memory `TurnDiffTracker`), and verifies harness mechanics offline in milliseconds via `rig-cassette` + `MockError::Stalled`. All pre-1.0 `rig` harness imports are fenced behind `cargo xtask check-boundaries`.
2. **Layer 2 — Rust Agent Runtime (`codebox-runtime`):** Emits typed `TurnProfile` + monotonic `SessionToolRatchet` via native `rig-typesafeai` (TypeSafe Jev) with per-field confidence headroom; runs physically read-only `InquiryResult` / `AnalysisResult` subagents with in-turn disk quote verification and `BlindPositionLedger`; and orchestrates the coarse 5-stage outer workflow on `graph-flow` (`default-features = false`, local JSON/SQLite checkpoints).
3. **Layer 3 — Pluggable `LanguageBackend` (`codebox-cxx`):** Isolates language-specific AST, LSP, build, and refactoring operations behind a 4-method async trait (`enclosing_symbol`, `scopes_declaring`, `verify_build_and_gates`, `refactor_tools`). Ships immediately in Phase 1 with `SubprocessCodeBoxBackend` wrapping the existing 22 `CodeBox/refactor/` CLIs, then migrates hot paths to native Rust `tree-sitter-cpp` + `rayon` + async `clangd` LSP in Phase 3.
4. **Layer 4 — Evaluation, Evolution & Model Training (`eval-train/` over `RunTrace`/ATIF):** Grades the compiled `codebox-rig -p ... --json` binary alongside legacy `claude-code`, `pi`, and `pydantic-codebox-harness` inside **Harbor** containerized `SequenceTree` tasks with **Inspect AI** multi-repeat standard errors; evolves prompts/policies via **GEPA / `gepars`** and bounded harness code via **RRSI** on Evolve+Val splits only; and trains local `llama.cpp` GGUF **Harness Adapter LoRAs** via **TRL `AsyncGRPOTrainer` + `OpenEnv` + `Harbor`** gated on a sealed held-out split.
