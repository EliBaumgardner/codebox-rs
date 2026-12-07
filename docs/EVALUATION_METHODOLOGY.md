# Evaluation Methodology & Interpretation Protocol (`codebox-rs`)

- **Last Updated:** 2026-12-05
- **Used by:** [`../AGENT_PROCEDURES.md`](../AGENT_PROCEDURES.md), *Decision values are measured, not chosen* and *Framework first* step 6, which send every measurement here.
- **Scope:** Standing scientific procedure for designing, running, auditing, and interpreting every benchmark or A/B test in `codebox-rs`. Exists specifically to prevent **Goodhart's Law** (optimizing proxy numbers instead of real engineering quality).

## 1. State the Hypothesis & Scope Boundary First

Before running any test or looking at a single number, write down two sentences:
1. **The exact question being tested** (e.g., *"Does pre-running `NativeCxxBackend` cut search latency without losing recall?"* or *"Does `codebox-rig` produce lower maintenance debt on follow-up changes than legacy hooks?"*).
2. **What this test explicitly cannot prove** (e.g., *"Level 1 audit speed cannot prove problem-solving depth or architectural quality"*).

Never reuse a Level 1 harness-mechanics test to make claims about Level 2 functional correctness or Level 3 architectural design.

## 2. Classify Every Metric (Never Optimize a Diagnostic)

Every number in a scorecard must be assigned one of three roles before the run:

| Role | Purpose | Rule |
| :--- | :--- | :--- |
| **Primary Outcome** | Directly measures the real engineering goal (hidden Catch2 + `-fsanitize=realtime` pass, `SWE-Maintain` follow-up pass/cost, end-to-end wall time) | The only metrics allowed to drive promotion or optimization decisions |
| **Guardrail** | Hard non-regression floor (anti-tampering checksums, zero forbidden cross-layer `#include` edges, zero crashes) | Binary pass/fail gate; never traded off for speed |
| **Diagnostic** | Explains *why* an outcome moved (output tokens, tool-call count, verbatim quote rate, rule categories mentioned) | Read for insight; **never** optimize directly or warp prompts/code just to push it up |

## 3. Audit the Grader Before Blaming the Model or Harness

Whenever a metric looks surprisingly bad or surprisingly good, **inspect the raw model output and grader code first** before touching the harness or prompts:
- Ask: *"Is this a real failure in agent behavior, or a measurement artifact in our regex/script?"*
- Concrete examples already caught in `codebox-rs`:
  - `0/4` valid citations turned out to be an absolute-vs-relative path mismatch in the grader, not bad citations.
  - `50%` verbatim quote accuracy on `with_codebox_rig` turned out to be a naive backtick substring check penalizing accurate paraphrasing when `NativeCxxBackend` had already grounded the exact `path:line`.

## 4. Control Confounders & Quantify Variance

- Run paired comparisons on identical tasks and commits; isolate model vs. harness effects using `Explanatory IRT` (`eval_suite/functional.py::fit_explanatory_irt`).
- Require `>= 3` independent repeats (`pass^k` / `Intersection@k`, bootstrap ±StdErr, or exact McNemar `p`) before claiming a real improvement on stochastic LLM runs.
- Keep `tasks/heldout/` strictly sealed from GEPA, RRSI, and manual prompt tuning.

## 5. Interpret Causality Before Acting (Mandatory 3-Question Review)

Every evaluation summary must answer three questions in plain language rather than dumping a table:
1. **What actually changed in agent behavior?** (e.g., fewer blind grep loops vs. skipping file reads.)
2. **Is the delta real engineering value or a Goodhart/measurement artifact?**
3. **What concrete action follows?** Choose one of: *keep as-is*, *fix a real harness defect*, *retire/scope a noisy metric*, or *escalate to a higher-level test (Level 2/3)*.

## 6. Retire or Narrow Bad Metrics Immediately

If a metric penalizes useful behavior or encourages token waste (like verbatim quoting in human-facing summaries when an AST tool already verified the line), **remove it from that test or restrict it strictly to the narrow context where it has real causal value** (such as unassisted inter-agent handoffs where Agent B plans without reading disk).

## 7. Rigorous Definition of "Regression" & Change Verification Order

In an LLM agent harness, never treat every score dip as a regression. Classify changes into three strict types:

1. **Deterministic Invariant Regression *(Always real — guard in `cargo test`)*:** A hard engineering contract breaks (e.g., `TestsDelegationGuard`, `MovedBlockCheck`, `TurnDiffTracker`, `-fsanitize=realtime`, or crash recovery).
2. **Statistical Outcome Regression *(Real only above noise)*:** A harness or model change causes a statistically verified drop (`pass^k` / McNemar `p < 0.05` across `>=3` repeats) on real coding outcomes (`Harbor` hidden tests or `SWE-Maintain` follow-up tasks).
3. **Fake "Regressions" *(Technical-debt bias — do NOT guard)*:** Single-run LLM variance (`n = 1`), diagnostic shifts when outcomes improved, or deleting obsolete workarounds that newer models no longer need.

### Mandatory 4-Step Change Verification Order
1. **Targeted test (does the new change work?):** Verify the specific invariant or failure class you set out to fix. Stop immediately if it does not improve the target.
2. **Non-regression check (`val`):** Confirm the change did not degrade other capabilities or `SWE-Maintain` maintenance cost.
3. **Retrain (optional, frozen milestones only):** Train LoRA weights only against a frozen, tagged `codebox-rig` binary—never against a moving harness.
4. **Sealed held-out evaluation (`heldout`):** Final promotion gate before merging to `main`.

