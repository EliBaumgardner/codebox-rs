# `codebox-rs` — Evaluation & Runtime Integration Implementation Plan

- **Last Updated:** 2026-12-05
- **Scope:** Concrete, dependency-ordered plan to close the 5 runtime integration disconnects and stand up the complete 5-pillar scientific evaluation, failure-capsule ledger, and two-speed offline realignment system.
- **Governing Protocol:** [`EVALUATION_METHODOLOGY.md`](EVALUATION_METHODOLOGY.md) *(3-type regression definition, Primary vs. Diagnostic metrics, 4-step change verification order)*
- **Companion Docs:** [`ARCHITECTURE.md`](ARCHITECTURE.md) | [`INTEGRATION_AND_EVAL_ROADMAP.md`](INTEGRATION_AND_EVAL_ROADMAP.md) | [`EVALUATION_AND_TRAINING.md`](EVALUATION_AND_TRAINING.md)

## Overview & Sequencing Rule

Do **not** run optimization (GEPA/RRSI) or RL retraining until Phases A–D are green. Each phase has a hard verification gate that must pass before starting the next:

```
Phase A (Real codebox-rig Agent Loop)
  -> Phase B (rig-cassette + Git Failure-Capsule Ledger)
    -> Phase C (Real Historical SequenceTree Harbor Corpus + Mutation/SWE-Maintain)
      -> Phase D (2x3 Factorial Matrix + Explanatory IRT + Blind Pairwise Elo Baseline)
        -> Phase E (Two-Speed Offline Realignment + GEPA/RRSI + Frozen-Milestone RLVR)
```

---

## Phase A — Wire the Real `codebox-rig` Runtime Vertical Slice

**Goal:** Eliminate Disconnects #1 and #2 so `codebox-rig` is a genuine multi-turn, tool-using agent (not a heuristic stub or external `agy` shim), guaranteeing zero train/eval/prod skew.

### Tasks
1. **Live `rig-core` Multi-Turn Agent Loop (`crates/codebox-rig-adapter/src/lib.rs`):**
   - Connect `rig-core 0.47` provider client (OpenAI-compatible / Gemini / Anthropic / local `llama.cpp` endpoint via `CODEBOX_BASE_URL` + `CODEBOX_API_KEY` + `CODEBOX_MODEL`).
   - Register real tools scoped by `TurnPolicyBridge`: `read_file`, `search_files`, `edit_file`, `run_gates`, and `refactor.*` wrappers from `codebox-cxx`.
   - Intercept every write tool call through `codebox-guardrails` (`MovedBlockCheck`, `OrphanedCallerCheck`, `TestsDelegationGuard`) and record pre/post file snapshots in `TurnDiffTracker`.
   - Emit every model turn, tool call, guardrail verdict, observation, and token usage entry to `RunTraceWriter` JSONL.
2. **Honor Config & Prompt Overrides (`crates/codebox-cli/src/main.rs`):**
   - Load `--turn-profile <toml>`, `--inquiry-prompt <md>`, and `--analyst-prompt <md>` into `HarnessRunner` so GEPA/RRSI can vary policies cleanly without recompiling.
3. **Wire `codebox-runtime` into `codebox-cli`:**
   - Add `codebox-rig workflow start|resume|status` backed by `build_outer_workflow()` + `JsonFileSessionStorage` (`.codebox/workflows/<run_id>.json`).
   - Wire `verify_claims_on_disk` as an in-turn retry loop strictly for read-only `inquiry`/`analyst` subagent handoffs (`BlindPositionLedger`).

### Exit Gate
- `cargo xtask check-boundaries` passes (zero `rig-harness`/`rig-ecs`/`rig-tui`/`rig-cassette` imports outside `codebox-rig-adapter`).
- `cargo test --workspace` passes, including deterministic offline tests verifying `MovedBlockCheck` retry recovery, `TestsDelegationGuard` blocking, and `RunTrace` JSONL multi-step output.
- One live multi-turn edit smoke test succeeds on a disposable `SequenceTree` git worktree.

---

## Phase B — `rig-cassette` Recording & Git-Backed Failure-Capsule Ledger

**Goal:** Replace `CodeBox/treeval/`'s bespoke ledger plumbing (~160 KB) with `rig-cassette` + a minimal git-backed failure-capsule inbox that keeps live sessions strictly read-only with respect to the harness.

### Tasks
1. **Passive Live Recording (`crates/codebox-rig-adapter/`):**
   - Enable `rig-cassette` (`effect_log::jsonl` + `traffic` + `scrub`) behind a clean adapter flag so every live `codebox-rig` session can write secret-scrubbed effect logs with zero latency impact on the request path.
2. **Lightweight Failure-Capsule CLI (`codebox-rig ledger record|list`):**
   - Implement a ~100-LOC ledger module writing structured JSON capsules into `.codebox/eval-ledger/capsules/<id>.json`:
     `{id, timestamp, repo, commit, diff_path, prompt, turn_profile, trace_path, subject, cause, split}`
   - Never modify harness prompts, trees, or Rust code during a live session—only append the capsule.
3. **Capsule-to-Regression Promoter (`eval-train/run_eval.py promote-capsule`):**
   - Promote a tagged failure capsule directly into either:
     - **Option A (Git-native, zero server):** a **Promptfoo** YAML assertion (for fast routing/prompt checks) or a **Harbor** commit-replay task (`scaffold-replay` for C++/Catch2 repo checks).
     - **Option B (Optional local UI):** export OpenTelemetry spans/datasets to self-hosted **Langfuse** or **Arize Phoenix**.

### Exit Gate
- Unit tests verify secret scrubbing, automatic `evolve`/`val`/`heldout` split tagging, and round-trip promotion of a failure capsule into a valid Harbor task directory.

---

## Phase C — Real Historical `SequenceTree` Level 2 & Level 3 Benchmark Corpus

**Goal:** Replace placeholder `solve.sh` tasks with a real, verifiable, anti-tamper-protected `SequenceTree` corpus covering bug fixes, whole-feature construction, architectural maintenance, and adversarial C++ behavioral checks.

### Tasks
1. **Container Environment Setup:**
   - Install `uv` and Docker (locally on macOS/Ubuntu or via cloud burst) and bake a pre-warmed `SequenceTree` CMake/Ninja/Clang/Catch2 base image so container startup stays fast.
2. **Mine 9–12 Real `SequenceTree` Tasks (Strictly Locked into 3-Way Split):**
   - **4–6 Historical Commit-Replay Tasks (`run_eval.py scaffold-replay`):** Real past bug fixes/refactors pinned to `<commit>^`, with hidden Catch2 test patches and anti-tampering checksums on `Tests/` and `CMakeLists.txt`.
   - **2–3 `FeatureBench`-Style Subsystem Excision Tasks (`run_eval.py scaffold-excision`):** Excise real self-contained `SequenceTree` modules (`Core/Traversal`, `Processor/Channels`, `Core/Script`) and verify both `fail-to-pass` and `pass-to-pass` targets.
   - **2–3 Chained `SWE-Maintain` Paired History-Carry Episodes (`PairedHistoryCarrySpec`):** Run Task $T_k$ twice—from the human commit (control) and from the agent's own $T_{k-1}$ commit (treatment)—scoring `architectural_regression` and `maintenance_penalty_loc_ratio`.
3. **Adversarial C++ Behavioral Oracle (`tests/test.sh`):**
   - Require Catch2 + `-fsanitize=realtime` clean pass.
   - Add Catch2 property-based generators (universal invariants) and a lightweight C++ mutant seeder computing `MutationOracleSummary` ($\text{MS} = |K|/|V|$ and `KillComplete@1`).
   - Run `StructuralDiffAnalyzer` automatically on every passing diff to enforce zero forbidden cross-layer `#include` edges.
4. **Lock the 3-Way Split:** Partition into `evolve/` (~50%), `val/` (~25%), and **sealed `heldout/`** (~25%) before running any agent optimization.

### Exit Gate
- 100% of tasks pass `harbor tasks test <task_dir> --solution` (oracle passes) and fail with an empty patch (`0%` false-pass rate).

---

## Phase D — Scientific Multi-Arm Baseline (`Explanatory IRT` + `pass^k` + Elo)

**Goal:** Quantitatively separate **model ability** from **harness effect** and establish statistically grounded baselines before tuning anything.

### Tasks
1. **2×3 Factorial Matrix Run on `val/`:**
   - Execute `[Cheap Model, Frontier Model] × [Raw Model, Legacy CodeBox hooks, codebox-rig]` across `>= 3` repeats per task via `eval-train/benchmark_arms.py` / Inspect AI.
2. **Psychometric & Statistical Analysis:**
   - Run `run_eval.py irt-decompose` to partition variance into `model`, `scaffold`, and `model × scaffold` interaction effects.
   - Report **Primary Outcomes** (`pass@1`, `pass^k`, `SWE-Maintain` penalty ratio, wall time) with bootstrap ±StdErr and exact McNemar `p`; keep token counts and tool counts strictly as **Diagnostics** (per `EVALUATION_METHODOLOGY.md`).
3. **Blind Architectural Grading:**
   - Run `BlindPairwiseArena` on tasks where multiple arms pass Level 2 tests, scoring anonymized `Candidate X` vs `Candidate Y` diffs against `SequenceTree` invariants to compute architectural Elo.
4. **Grader Audit:** Manually inspect raw trajectories for any unexpected metric swings to confirm zero measurement artifacts before recording the baseline.

### Exit Gate
- Baseline scorecard committed to `eval-train/artifacts/baseline_v1.json` with documented causal findings.

---

## Phase E — Two-Speed Offline Realignment, GEPA/RRSI & Milestone RLVR

**Goal:** Close the continuous-improvement loop safely using a fresh, blind critic/proposer strictly outside live sessions, governed by the 4-step verification order.

### Tasks
1. **Offline Realignment Runner (`eval-train/rrsi_loop.py` + `gepa_optimize.py`):**
   - Group unaligned failure capsules from `.codebox/eval-ledger/capsules/` by `(subject, cause)`.
   - Spawn a **fresh, blind critic/proposer** on a candidate branch of `codebox-rs` (restricted to allowed prompt/policy/adapter paths).
   - Enforce the **4-step verification order** on every candidate:
     1. *Targeted test:* Candidate binary fixes the targeted failure class (stop immediately if not).
     2. *Non-regression (`val`):* `cargo test` + `cargo xtask check-boundaries` + `pass^k` + `SWE-Maintain` show no Type 1 invariant or Type 2 statistical outcome regressions.
     3. *Sealed `heldout` check:* Run once before merging a sprint to `main`.
     4. *Promote:* Merge to `main` and rebuild `target/release/codebox-rig`.
2. **Optional Loop 4 RLVR (Frozen Milestones Only):**
   - Only after the harness stabilizes at a tagged release (`codebox-rig@vX.Y`), run `TRL HarnessAsyncGRPOTrainer` + `OpenEnv` + `Harbor` on cloud GPU burst *inside that exact frozen binary* to train a local `llama.cpp` Harness Adapter LoRA, gating secondary shaping rewards strictly on `R_pass == 1.0`.
3. **Phase 4 Legacy Retirement Gate (Future):**
   - Keep the legacy CodeBox hook setup and the Pydantic prototype intact until `codebox-rig` beats the legacy arm on sealed `heldout/` across `pass^k`, `SWE-Maintain` maintenance cost, and wall-clock/token efficiency.

### Exit Gate
- At least one end-to-end offline realignment cycle (capsule → candidate branch → targeted fix → `val` non-regression → `heldout` check → merge) succeeds cleanly without manual rescue.
