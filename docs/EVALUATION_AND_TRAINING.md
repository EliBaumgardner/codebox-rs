# Scientific Evaluation, Evolution & Training Plan (`codebox-rs`)

- **Last Updated:** 2026-12-05
- **Status:** Modular 3-Level / 5-Pillar Suite Implemented & Verified (`eval-train/eval_suite/`, `eval-train/run_eval.py`, 5/5 unit tests passing; 12 locked `SequenceTree` Harbor tasks)
- **Companion Docs:** [`EVALUATION_METHODOLOGY.md`](EVALUATION_METHODOLOGY.md) | [`ARCHITECTURE.md`](ARCHITECTURE.md) | [`FUTURE_AVENUES.md`](FUTURE_AVENUES.md) | [`archive/IMPLEMENTATION_PLAN_COMPLETED.md`](archive/IMPLEMENTATION_PLAN_COMPLETED.md)

## 1. Core Principle: Do Not Conflate Harness Mechanics, Problem-Solving, and Architecture

Standard single-shot `pass@1` benchmarks systematically mix together **base model capability**, **harness scaffolding**, **weak unit tests**, and **architectural debt**. `codebox-rs/eval-train/` strictly separates evaluation into **three levels** and **five scientific pillars**, all operating over one canonical **`RunTrace` / Harbor ATIF-v1.8** trajectory contract:

| Level | Question Answered | Implemented Module / Tooling | Primary Metrics |
| :--- | :--- | :--- | :--- |
| **Level 1 — Harness Mechanics** | Does the harness reduce latency/tokens and enforce grounding without crashing? | `cargo test` (`rig-cassette`), `run_eval.py mechanics` (`ab_compare_flash.py`), `codebox-rig benchmark` | Wall time (`s`), speedup (`x`), `est_output_tokens`, `citation_precision_pct`, `quote_accuracy_pct` (disk-verified), GT recall, rule coverage, `RunTrace` emission |
| **Level 2 — Functional Problem-Solving** | Can the model + harness actually solve hard multi-file bugs and features reliably? | `eval_suite/functional.py` (`scaffold-replay`, `scaffold-excision`, `irt-decompose`), Harbor tasks (`evolve`/`val`/`heldout`), Inspect AI | Hidden-test `pass@1`, **`pass^k` / `Intersection@k`** consistency, **Explanatory IRT** (`model`, `scaffold`, `pair` variance), McNemar exact `p`, bootstrap ±StdErr |
| **Level 3 — Architectural & Behavioral Quality** | Does the passing solution hold up architecturally and survive adversarial faults? | `eval_suite/architecture.py` (`structural`, `pairwise-elo`, `PairedHistoryCarrySpec`, `MutationOracleSummary`) | Cross-layer `#include` violations, **SWE-Maintain** paired maintenance-penalty ratio, **C++ Mutation Score ($\text{MS}=|K|/|V|$)** + PBT invariants + `-fsanitize=realtime`, **Blind Pairwise Elo** |

## 2. Five Research-Grounded Evaluation Pillars (Verified 2026-12-05)

1. **Psychometric Model-vs-Scaffold Decomposition (`Explanatory IRT` + `pass^k`):**
   - Grounded in [Explanatory Item Response Theory for Coding Agents (arXiv:2611.41619, Nov 2026)](https://arxiv.org/html/2611.41619v1) and [Evaluating Agentic Capabilities Before Post-Training (arXiv:2610.19425, Oct 2026)](https://arxiv.org/html/2610.19425).
   - `eval_suite/functional.py::fit_explanatory_irt` partitions trial pass/fail outcomes into `model`, `scaffold`, and `model × scaffold` interaction variance components; `compute_pass_pow_k` measures reliability across all `k` repeats rather than lucky single hits.
2. **Paired History-Carry Maintenance (`SWE-Maintain` Protocol):**
   - Grounded in [SWE-Maintain (arXiv:2610.14768, Oct 2026)](https://arxiv.org/html/2610.14768v1) and [Benchmarking Coding Agents under Evolving Requirements (arXiv:2610.35488, Oct 2026)](https://arxiv.org/html/2610.35488v2).
   - `PairedHistoryCarrySpec` / `PairedHistoryCarryResult` run follow-up Task $T_k$ twice—from the human developers' commit (control) and from the agent's own prior commit (treatment)—objectively measuring architectural debt via `architectural_regression` and `maintenance_penalty_loc_ratio`.
3. **Dependency-Graph Feature Excision & Long-Horizon Evolution (`FeatureBench` & `SWE-EVO`):**
   - Grounded in [FeatureBench (arXiv:2602.10975, Feb 2026)](https://arxiv.org/html/2602.10975v1) (where frontier models drop from `74.4%` on SWE-bench bug fixes to `11.0%` on whole-feature construction) and [SWE-EVO (arXiv:2512.18470)](https://arxiv.org/html/2512.18470v1) (`65%` -> `21%` on multi-PR release evolution).
   - `run_eval.py scaffold-excision` generates Harbor v1.4 tasks that excise entire `SequenceTree` subsystems and verify both `fail-to-pass` and `pass-to-pass` targets.
4. **Adversarial Behavioral Oracles (Property-Based Testing + C++ Mutation Score):**
   - Grounded in [PBT-Bench (arXiv:2605.15229, Oct 2026)](https://arxiv.org/html/2605.15229v4), [Can Coding Agents Write and Transpile Unit Tests? (arXiv:2611.21797, Nov 2026)](https://arxiv.org/html/2611.21797v1) (which shows C++ has the lowest mutant kill probability across languages), and [KillComplete@1 (arXiv:2610.36584, Oct 2026)](https://arxiv.org/html/2610.36584).
   - `MutationOracleSummary` tracks `mutation_score`, `kill_complete`, PBT invariant pass rate, and `-fsanitize=realtime` cleanliness.
5. **Structural Coupling Checks + Blind Pairwise Elo:**
   - `StructuralDiffAnalyzer` flags forbidden cross-layer `#include` edges (`Source/Core/` -> `Processor/` or `Editor/`, `Source/Processor/Playback|Channels/` -> `Editor/`).
   - `BlindPairwiseArena` randomizes `Candidate X` vs `Candidate Y` labels on passing diffs and computes Elo ratings without halo bias.

## 3. Strict 3-Way Anti-Leakage Split & Closed-Loop Optimization

- **`tasks/evolve/` (6 starter tasks):** Used for GEPA reflective mutations (`gepa_optimize.py`) and RRSI failure analysis (`rrsi_loop.py`).
- **`tasks/val/` (3 starter tasks):** Used strictly for GEPA Pareto-front selection and RRSI candidate acceptance (`cargo test` + `cargo xtask check-boundaries` + Harbor val delta `>= min_delta`).
- **`tasks/heldout/` (3 starter tasks):** **Sealed.** Never inspected by GEPA reflection LMs, RRSI proposers, or manual prompt tweaks; run only at formal phase promotion gates.
- **Loop 4 (Optional Cloud-GPU RLVR):** Only after Loop 3 (GEPA + RRSI) stabilizes, train a **Harness Adapter LoRA** via `TRL HarnessAsyncGRPOTrainer` + `OpenEnv` + `Harbor` (exported to GGUF for local `llama.cpp`), gating secondary shaping rewards strictly on `R_pass == 1.0`.

## 4. Operating Procedures (`eval-train/run_eval.py`)

```bash
cd /Users/elibaumgardner/Documents/GitHub/codebox-rs/eval-train

# Level 1 — Multi-metric harness & grounding A/B benchmark
PYTHONPATH=. python3 run_eval.py mechanics --runner agy --model "Gemini 4 Hydrogen (Low)"

# Level 2 — Scaffold a real SequenceTree git commit-replay Harbor task
PYTHONPATH=. python3 run_eval.py scaffold-replay \
  --task-id st-replay-example --split val \
  --parent-commit <parent_sha> --solution-commit <fix_sha> \
  --problem "Describe the real bug or invariant without leaking test assertions."

# Level 2 — Decompose model vs scaffold vs pair variance from trial JSON
PYTHONPATH=. python3 run_eval.py irt-decompose --trials artifacts/trials.json

# Level 3 — Structural diff & cross-layer include boundary check
PYTHONPATH=. python3 run_eval.py structural --repo /Users/elibaumgardner/Documents/GitHub/SequenceTree --rev-range HEAD~1..HEAD

# Level 3 — Compute blind pairwise Elo from recorded matches
PYTHONPATH=. python3 run_eval.py pairwise-elo --matches artifacts/pairwise_matches.json
```

### Hands-Free `agy` Execution Bridge
Because sandboxed agents cannot access macOS Keychain or `/Applications/Antigravity.app`, run `scripts/eval-watcher.sh` once in Terminal (`nohup .../scripts/eval-watcher.sh > /tmp/codebox-eval-watcher.log 2>&1 & disown`). Agents can then enqueue JSON jobs in `.eval-queue/pending/` and read completed results from `.eval-queue/done/`.
