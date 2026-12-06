# `codebox-rs` — Evaluation Changes, Integration Audit & Active Exploration

- **Last Updated:** 2026-12-05
- **Purpose:** Living tracker for (1) the evaluation architecture changes we are actively adding, (2) the honest end-to-end integration status of `codebox-rs` as a coherent runtime, and (3) the open design questions we are currently exploring.
- **Companion Docs:** [`ARCHITECTURE.md`](ARCHITECTURE.md) | [`EVALUATION_METHODOLOGY.md`](EVALUATION_METHODOLOGY.md) | [`EVALUATION_AND_TRAINING.md`](EVALUATION_AND_TRAINING.md) | [`FUTURE_AVENUES.md`](FUTURE_AVENUES.md)

## 1. Evaluation Changes Added & Verified (2026-12-05)

- **Modular 3-Level / 5-Pillar Suite (`eval-train/eval_suite/` + `eval-train/run_eval.py`, 5/5 unit tests passing):**
  - *Level 1 (Harness Mechanics):* `ab_compare_flash.py` (latency, est. output tokens, citation precision, GT recall, `RunTrace` emission) + host-side `scripts/eval-watcher.sh` for hands-free `agy` runs.
  - *Level 2 (Functional & Psychometric):* `eval_suite/functional.py` — `CommitReplaySpec` (`scaffold-replay`), `FeatureExcisionSpec` (`scaffold-excision` / `FeatureBench`), `fit_explanatory_irt` (`model` / `scaffold` / `pair` variance decomposition), `compute_pass_pow_k` (`pass^k` reliability), `bootstrap_stderr`, and `mcnemar_exact_p`.
  - *Level 3 (Architecture & Behavioral Oracles):* `eval_suite/architecture.py` — `StructuralDiffAnalyzer` (cross-layer `#include` coupling checks, verified live on `SequenceTree HEAD~1..HEAD`), `PairedHistoryCarrySpec`/`Result` (`SWE-Maintain`), `MutationOracleSummary` ($\text{MS} = |K|/|V|$ + PBT + `-fsanitize=realtime`), and `BlindPairwiseArena` (seeded X/Y anonymization + Elo).
- **Anti-Goodhart Interpretation & Regression Protocol (`docs/EVALUATION_METHODOLOGY.md`):**
  - Separates **Primary Outcomes**, **Guardrails**, and **Diagnostics** (never optimizing a diagnostic directly—e.g., verbatim quote matching is scoped strictly to unassisted inter-agent handoffs, not human-facing AST-grounded summaries).
  - Codifies the **3-Type Regression Definition** (Type 1 Deterministic Invariant, Type 2 Statistical Outcome, Type 3 Fake/Technical-Debt Regression) and the **4-Step Change Verification Order** (*Targeted Test → Non-Regression → Retrain on Frozen Milestone → Sealed Held-Out*).

## 2. Honest End-to-End Runtime Integration Audit (Current Disconnects)

While every individual crate and eval module compiles and passes unit tests in isolation, **five concrete wires are still disconnected** before `codebox-rs` operates as a single coherent runtime:

| # | Disconnect | Current Reality | Required Fix |
| :--- | :--- | :--- | :--- |
| 1 | **No live multi-turn LLM + tool loop in `codebox-rig`** | `HarnessRunner::execute_headless` runs `TurnProfile::classify_heuristic` and writes 2 stub JSONL lines; `--turn-profile` and prompt flags are parsed by `clap` but not loaded | Wire `rig-core` (OpenAI-compatible / Gemini / Anthropic / local `llama.cpp`) + file/AST tools + `codebox-guardrails` pre-tool interception + `TurnDiffTracker` into `codebox-rig-adapter` and `codebox-cli` |
| 2 | **`codebox-runtime` disconnected from `codebox-cli`** | `graph-flow` outer workflow, `JsonFileSessionStorage`, `BlindPositionLedger`, `verify_claims_on_disk`, and `BatchTriageEvaluator` only run in unit tests | Expose `codebox-rig workflow` and wire `verify_claims_on_disk` in-turn retry into read-only `inquiry`/`analyst` subagent runs |
| 3 | **Live A/B test is an external shim, not `codebox-rig` acting as an agent** | `ab_compare_flash.py` calls `codebox-rig gates --backend native-cxx` and injects stdout into `agy` | Point `eval-train` at the real multi-turn `codebox-rig` binary once Disconnect #1 is closed |
| 4 | **Closed 2026-12-05: Harbor Level 2/3 tasks run end-to-end in Docker** | 8 Harbor tasks (5 commit-replay, 3 excision) plus 3 SWE-Maintain episodes in `corpus_manifest.json`; the oracle passes all 8 and an empty patch fails all 8. The 12 placeholder tasks and the 2 replay tasks no check could grade sit in `tasks/unverified/` | Make the `tasks/unverified/` tasks real (a reference solution plus a check that fails on the starting commit) before moving any back into a split |
| 5 | **No live recording or failure-capsule bridge** | `rig-cassette` is an optional Cargo feature not yet wired into live runs; failed turns do not emit failure capsules | Wire `rig-cassette` (`effect_log::jsonl` + `traffic`) and a lightweight failure-capsule writer feeding the offline realignment queue |

## 3. Active Exploration Right Now (Open Decisions)

1. **Failure-Ledger & Regression Tooling (Replacing `CodeBox/treeval/` Without Reinvention):**
   - *Option A (100% git-native, zero servers):* `rig-cassette` (`effect_log::jsonl` + `traffic`) + thin failure tagger (`{subject, cause, commit, split}`) promoting failures into **Promptfoo** YAML suites and **Harbor + Inspect AI** commit-replay tasks.
   - *Option B (Local searchable UI):* OpenTelemetry spans exported to self-hosted **Langfuse** or **Arize Phoenix** for one-click trace-to-dataset promotion and side-by-side experiment diffs.
2. **Two-Speed Self-Realignment (Replacing Live Inline `/realign`):**
   - Live `codebox-rig` stays strictly **read-only with respect to itself**—capturing immutable traces and failure capsules with zero mid-session self-surgery.
   - Offline realignment runs in a **fresh, blind critic/proposer** on a candidate branch, gated on the 4-step order (*Targeted Test → Non-Regression `val` → Sealed `heldout` → Promote*).
3. **Control-Plane vs. System-Under-Test Separation:**
   - **Never** use a separate agent harness for eval or RL training (causes `model × scaffold` train/prod skew).
   - **Always** keep the outer eval/training control plane (`eval-train/`) strictly separate from the frozen `codebox-rig` binary under test, communicating only through: (1) tagged binary + config in, (2) immutable `RunTrace` + failure capsules out, and (3) atomic branch promotion to `main`.

## 4. Ordered Next Execution Plan

1. **Wire the vertical slice inside `codebox-rs`** (Disconnects #1 & #2): real `rig-core` multi-turn tool loop + `codebox-guardrails` + `TurnDiffTracker` + `--turn-profile`/prompt loading + `workflow` subcommand.
2. **Choose and wire the failure-ledger layer** (Option A git-native `rig-cassette` + `Promptfoo`/`Harbor` vs. Option B `Langfuse`/`Phoenix`).
3. **Author 3 real historical `SequenceTree` Level 2/3 tasks** (commit replay + `SWE-Maintain` paired history-carry) with real Catch2 oracle solutions.
4. **Run the 2×2 `Explanatory IRT` + `SWE-Maintain` comparison** (`codebox-rig` vs. the legacy `CodeBox` hooks) on `val`, keeping `heldout` sealed for promotion.
