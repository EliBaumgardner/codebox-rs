# Evaluation Methodology & Interpretation Protocol (`codebox-rs`)

- **Last Updated:** 2026-12-15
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

## 4. Control confounders and quantify variance

Pair arms on the same task start, instructions, model revision, worker image, permissions and attempt budget. Randomize execution order within each pair. Count distinct task families separately from repeated samples of one task. Size the panel and repeats from pilot variance and the precision needed for the proposed claim. Three repeats alone establish no confidence level. A model comparison requires another experiment with the harness fixed.

## 5. Interpret Causality Before Acting (Mandatory 3-Question Review)

Every evaluation summary must answer three questions in plain language rather than dumping a table:
1. **What actually changed in agent behavior?** (e.g., fewer blind grep loops vs. skipping file reads.)
2. **Is the delta real engineering value or a Goodhart/measurement artifact?**
3. **What concrete action follows?** Choose one of: *keep as-is*, *fix a real harness defect*, *retire/scope a noisy metric*, or *escalate to a higher-level test (Level 2/3)*.

## 6. Retire or Narrow Bad Metrics Immediately

If a metric penalizes useful behavior or encourages token waste (like verbatim quoting in human-facing summaries when an AST tool already verified the line), **remove it from that test or restrict it strictly to the narrow context where it has real causal value** (such as unassisted inter-agent handoffs where Agent B plans without reading disk).

## 7. Preserve solved work

A deterministic contract failure, a lower observed task success rate and a statistically supported decline require different reporting. List each lost task even if several other tasks improve. Keep the incumbent when information is missing or the result is inconclusive. A finite benchmark cannot guarantee no future regressions.

## Offline campaigns

For desktop runs, follow the [remote operator guide](REMOTE_DESKTOP_RUNBOOK.md#run-an-isolated-baseline) for controller access, inference scheduling and interrupted runs. Changing the host or worker image requires a fresh baseline and calibration.

Follow the [agent playbook](../eval-train/EVALUATION_PLAYBOOK.md) for research notes, task curation, a runnable baseline and evidence review. From `eval-train/`, use `python3 run_eval.py baseline --plan input.json --out artifacts/incumbent/run` with one isolated baseline arm, zero retries and no validation cases. The separate `baseline.json` reports raw verified attempts and per-task reliability. The controller regrades submissions before indexing protected successes in `positives.json`. A baseline run cannot produce a search authorization.

### Authority and inputs

Use a frozen copy of the evaluator. Its operator owns plans, evidence, scoring and release decisions. Keep private data under a separate evaluator account outside the repository, development artifacts and synced directories. The Docker worker sees a disposable workspace, its own binary, optional profile and a local model relay. The controller meters requests, collects edits and grades them on a clean copy with hidden files. Only use `"image": null` for trusted native diagnostics on a disposable host. Native processes have host access.

Start with [the example plan](../eval-train/campaign.example.json). Give each arm a binary and optionally a turn profile. Use a distinct candidate and record the deployed release as `baseline`. Add a fixed `milestone` for cumulative comparisons. Hashes bind the evaluator, fixture contents, image, profiles and binaries to the run. The provider operator must pin the model revision, inference settings and routing. The meter enforces the requested model name and endpoint. A revision string alone cannot detect a silently replaced deployment.

### Sampling and measurements

- Sample representative successes and failures from real work, including debugging, build repair, interface compatibility, refactoring and follow-ups. Keep related repositories, commits, near-duplicates and episodes in one family and partition. The loader catches duplicate starting trees and conflicting family labels. Curators must check semantic overlap, training contamination, task difficulty and platform coverage.
- Use `evolve` for diagnosis and proposal feedback, `val` for choosing a finalist, `retention` for previously solved work and a fresh external `heldout` batch for confirmation. Repeatedly consulted validation data is development evidence. Handpicked capsules become development tasks. Set `CODEBOX_RECORD_START=1` when tracing to record a clean pre-turn revision. Dirty and older sessions need a curator-supplied start. Verify the reference fix before admission.
- Each C++ pack contains `task.json`, `workspace/`, a reference overlay in `solution/` and evaluator checks in `hidden/`. Include regression assertions in the final command. The untouched tree must fail and the reference must pass. Check alternative correct implementations, wrong answers, missing files and missing tests when authoring packs. Declared `forbidden_modified_paths` and hidden file paths cannot be edited.
- For a session, set `followups` to additional user messages and `checkpoints` to one test command before each follow-up. Each checkpoint should require the work completed so far. The reference must also pass every checkpoint. The CLI reads JSON strings through `--session-jsonl`, reusing one interactive session. The controller snapshots the tree between turns. Keep separate plans for sessions and single prompts.
- SequenceTree Harbor tasks run independently of the pack runner. The six shipped development and validation tasks collect Source, Tests and CMakeLists.txt for a separate verifier, including file deletions. The save-on-explicit task also transfers its declared submodule revision. Regrade the recorded artifact when investigating a grader change. This contract covers only those paths. Require a representative repository run before applying conclusions from small packs to SequenceTree.

For the isolated PC evaluator set `CODEBOX_EVAL_DESKTOP=1` and pin `context_window`. The controller verifies the served window and counts the templated prompt with the local server before each inference. A refused request, unavailable count or disagreement with provider usage disqualifies the attempt. Replay verifies each reservation against the original usage ledger.

For budgeted objectives specify `max_output_tokens` and `token_cap`. For the local coder use `"objective": "local_accuracy"`, `"context_window": 16384`, `"reply_reserve": 4096` and `"reasoning_effort": "xhigh"`. Omit both token caps and set retries to zero. The reserve guides input fitting. The proxy offers the remaining window up to any smaller explicit request limit and preserves calls with reasoning disabled. The worker still has a time limit. Record both total and family-weighted spend. Neither vetoes a local gain. Missing measurements, violations and observed losses still block qualification.

From `eval-train`, run `python3 plan_calibration.py --plan planning.json --out artifacts/planning` on a development-only plan containing one baseline arm, at least three repeats and enough trials for two copies. The controller pairs identical builds in randomized order and regrades the submissions. Inspect `planning.json` in the output for the best attainable family result under those observed controls. This is a feasibility estimate only. Freeze fresh cases and one manual change for actual calibration.

The desktop worker reserves time for the last shell command and for submission. It shares one deadline across turns. Until that reserve it requests at most 35 output tokens per remaining second, based on the PC's observed generation rate with a safety margin. When fewer than 512 tokens fit in that time estimate it asks for a final answer of up to 512 tokens with tools disabled and the configured reasoning effort preserved. The model can still use a full context window when time permits. A hard timeout remains an invalid trial. Planning stops on invalid trials and preserves the reservation.

For the opt-in [local delivery diagnostic](../eval-train/guide/token-optimization.md#delivery-diagnostic) only, the timing arm reserves 35 seconds for submission and two seconds for the last shell command at the end of the working interval. Earlier commands can still run for up to 60 seconds. The shell allowance is reduced when less time remains before submission, with a one-second minimum. The controller still stops the entire process after 240 seconds. The shell interval is a request-boundary measurement that includes overhead. It is unsuitable for estimating the duration of arbitrary production builds.

For [conditional correction](../eval-train/guide/token-optimization.md#conditional-check-and-correction), keep the ordinary 145-second working period. Only a failed automatic check after a real edit opens a single bounded corrective reply, with a new check and a tools-disabled final answer. The worker never sees the independent grader. Log the activation and check outcome. Keep a seeded fault smoke check separate from scored assignments.

For the focused comparison, count a delivered source change only if the submitted content differs from the starter on a task-authorized path. Count unsuccessful write calls separately from whole attempts without a changed file. Report public check failures, rechecks, independent grades and handoffs separately. An unscored prefix replay tests a particular transition and must stay out of performance denominators.

The local model can continue after an empty length cutoff in a fresh context under the same deadline. Record every restart and charge all calls to the original attempt. The isolated verifier reports `missing_edit` for no net submitted change. Distinguish that from an edited submission failing its checks and from an invalid attempt. Report submitted accuracy only where edits exist, alongside the submission rate and successes per attempt. Keep the paired all-attempt comparison and the retention rule intact so deleting hard submissions cannot improve the decision.

### Feasibility before inference

The [paired control diagnostic](../eval-train/results/2026-12-17-positive-controls.md) measures the response to a known increment under unchanged control variation. Inspect the planned minimum number of winning families and report how many failures have a same-task passing witness. Report verified delivery separately from functional correctness.

Use the [design study](../eval-train/EVALUATION_PLAYBOOK.md#design-study) to compare possible samples and replay saved interventions. Keep the standardized workload and protected behaviors fixed across candidates. Select a separate development sample by the workflow the proposed change can affect. Record actual exposure from traces for every assignment, including failures. Report the whole assigned sample first. A subgroup defined by what the candidate did during execution can be biased. A diagnostic gain requires fresh confirmation before claiming transfer.

Start with the [research procedure](../eval-train/EVALUATION_PLAYBOOK.md#decide-whether-another-run-can-change-the-decision). Save the following evidence in the run protocol. The CLI checks structural limits only. The remaining checks are operator responsibilities.

1. **Can the design pass at all?** From the evaluator's `eval-train` directory use `python3 run_eval.py calibrate --plan plan.json --preflight`. Supply the full pinned calibration plan including a manual candidate and retention cases. Normal plan validation still requires accessible files and a locally available worker image. The command launches no solver, writes no receipt and cannot authorize search. Exit 2 for an impossible sign or repeat requirement. Exit 0 leaves difficulty and power unknown. Invalid inputs can fail earlier during plan validation. Fresh `local_accuracy` calibrations also run this check automatically before workers. Historical replay uses its original frozen evaluator.
2. **How many gains are possible?** With F development families and D development tasks the optimistic accuracy bound is min(F, D minus one). At least one task must already pass every baseline repeat. Its family may still gain on another task. For token savings the bound is F. With W wins and no losses the smallest sign tail is 2 raised to minus W. At 0.05 four wins fail and five can pass. Every development and retention task requires all three arms. Separate session plans must qualify independently.
3. **Do past results leave room?** On compatible complete development records replay the unchanged controls and a hypothetical perfect candidate through the actual comparison and calibration logic. Check stable successes, retention, vetoes and sign margins. Report the best attainable result and the reason for any failure. The `headroom` result alone tests only the sign condition. An invalid comparison cannot qualify. Hypothetical missing-grade bounds are sensitivity checks only.
4. **Will the test detect a useful change?** Before new results, specify the smallest benefit worth acting on, tolerable losses, false qualification risk and desired detection probability. Justify each from the decision. Estimate paired variation from comparable tasks. Test a range of gains, including small gains, and uncertainty in those estimates. Vary task breadth and repetitions within a fixed runtime. Resample independent families with paired arms, repeats and ordering blocks intact. Model plausible targeted and broad changes, ties, loss vetoes and invalid runs. Replay the exact decision with an identical control, a no-change probe and positive and negative scenarios. Record seeds, assumptions, simulation uncertainty, rates of false qualification, detection, inconclusive results and sensitivity to removing each family. Include the number of proposals and interim looks when evaluating repeated selection. A test of average gain alone can greatly overstate detection under the current vetoes.
5. **Proceed, investigate or stop.** Advance only when the planned design meets those targets across defensible assumptions. Otherwise identify the missing measurement or redesign the panel. If precision is inadequate, label the result inconclusive. Keep the active thresholds fixed. Evaluate alternatives offline before adopting them.

Estimate unchanged-run variation on the fixed panel with matched repeats, reporting failures and order effects. For generalization report paired differences with a family-level interval, resampling whole families and retaining all repeats. Report the raw number of informative families. A narrow estimate on an easy panel does not establish low noise on difficult work. Repeat whole searches separately to assess reproducibility.

### Calibration before search

**Scope update, December 16.** The [RRSI entry plan](../eval-train/guide/rrsi-entry-plan.md) supersedes the recurring manual-win requirement for the recursive design. The three-arm instructions below describe existing software and historical reproduction. Version 2 requires complete offline qualification and audited unchanged controls. The [pilot failed sensitivity](../eval-train/results/2026-12-16-rrsi-v2.md). The production criteria are unchanged.

The [December 14 PC calibration replay](../eval-train/results/2026-12-14-rrsi-calibration.md) shows how to check whether a panel can detect an improvement before another full run. It covers all four recorded campaigns, the 16K context window and the proposed local accuracy objective. The replay uses synthetic outcomes only for diagnosis. The rules below still govern readiness.

The [current evaluation decisions](../eval-train/guide/decisions.md) record the local C++ experiment, its comparisons, failures and open limitations.

Use `python3 run_eval.py calibrate --plan plan.json --out artifacts/calibration`. The [diagnostic example](../eval-train/calibration.example.json) runs one repeat. Set a real revision, repeat count and trial budget before collecting search evidence. A run uses three arms on every development and retention case, with no retries. Keep single-turn and session plans separate. A session must pass its checkpoints and preserve prior behavior in the final tests.

1. Establish that the untouched fixture fails and its reference passes. Reject unchanged submissions. Replay known scoring examples for useful and efficient changes, ties, a cheaper failure, masked regressions, retention losses, excess cost and missing usage. Their costs are synthetic. They cannot establish model sensitivity.
2. Freeze one manual candidate, the incumbent and an identical copy of the incumbent. The controller randomizes order, excludes validation and regrades recorded submissions. It checks provider counts against the wire ledger. The positive index records actual passing retention trials, their fixture and binary hashes, submission digest and cost. It never promotes validation examples or reference answers to observed successes.
3. Require three or more repetitions, stable baseline success on development, at least one retention case solved every time by all three arms, and a useful development gain under the declared objective. Fail closed on losses, an eligible identical control, incomplete evidence or grader disagreement. A token-only win requires solved work.
4. For each development family sum task gains minus absolute same-build deviations. Ignore zero margins and compare the upper binomial tail for the remaining positive signs to the smaller of 0.05 and the planned alpha. The deduction shares the baseline with the gain and penalizes variation in either direction. Fair independent signs after this deduction are not established. Treat the tail as a readiness rule. Measure false qualifications by replaying the whole procedure. The threshold alone gives no measured error rate or release guarantee.
5. Both search entry points recompute readiness from the frozen evidence before proposing anything. Replacing the model, evaluator, image, profiles, development fixtures or binaries requires new calibration. A changed validation pool must remain private and independent of development. Controller files require independent access control. Hashes alone do not make records tamper-proof.

Keep end-to-end routing separate from a fixed-code-mode experiment. A write permission does not guarantee code-mode tool selection. A coding request routed to chat counts as an end-to-end failure. Check the recorded policy and actual tool calls. Record the model template and generation limits. A plan can request `max_output_tokens` per response in addition to the episode cap. Check that the provider honors it.

The approach follows [EvalPlus](https://arxiv.org/abs/2305.01210) on testing beyond easy positives, [tau-bench](https://arxiv.org/abs/2406.12045) on repeated task reliability and [adaptive holdout research](https://arxiv.org/abs/1506.02629) on limiting feedback from selection data. These design choices apply to a black-box search over discrete edits. There is no differentiable path from the independent compiler verdict to the model weights.

### Implementing and verifying RRSI

The [recursive controller](../eval-train/guide/rrsi.md) pairs each qualified selector with recursive and fixed-base lanes, preserves the historical floor and reserves private comparisons for research. The [December 16 verification](../eval-train/results/2026-12-16-rrsi.md) used scripted proposals. It establishes no model improvement. The older command below remains available for historical fixed-base work.

The current [search loop](../eval-train/rrsi_loop.py) starts each proposal from the same export and supplies the two most recent feedback entries. It is bounded proposal search. Its local accuracy prompt asks for higher verified success with token use recorded separately. Budgeted prompts retain their token instruction. Passing calibration only permits this next experiment. Do not describe the loop as a replication of [Google RRSI](https://arxiv.org/html/2609.24972v3).

For recursive implementation, preserve a fixed original reference, an accepted parent and a running best score separately. Freeze model, objective, budgets, acceptance policy and unchanged-run tolerance before search. Require a general hypothesis, reject benchmark-specific shortcuts before scoring and keep the full development history of accepted and rejected attempts. Record each parent hash, attempted change, outcomes, cost and reason. Advance the parent only after the declared checks. Verify on scripted histories that a rejection leaves the parent untouched, an acceptance carries forward, and accumulated drift cannot evade the running floor. Keep deterministic protections and the independent grader outside the editing boundary.

Compare with an unchanged control and an equal-budget fixed-base search. Measure both development and transfer. Freeze the finalist before accessing fresh confirmation families. Keep private outcomes out of proposal feedback. Retire exposed cases if used to revise a candidate. Repeat the entire search independently before claiming reproducibility. Report local deviations from the paper, including the accuracy objective and any omitted cost or novelty rule. Human review remains required.

### Promotion evidence

Read the [pilot report](../eval-train/results/2026-12-16-promotion.md) for a release that required a decision on an existing failure before installation. Follow the [PC release procedure](../eval-train/guide/promotion.md). A deterministic compiler-confirmed correction supports only the affected check. A broader model claim needs separate paired evidence, validation, protected retention and fresh confirmation. Exposed examples become regression tests. A human reviews the final evidence and exact executable before installation.

### Search, spend and interpretation

`rrsi-realign --plan` runs bounded black-box search over discrete Rust edits. No model weights change. A fixed proposer receives only development examples and previous development feedback. The controller rebuilds a validated patch on a fresh committed export, runs workspace tests and boundary checks offline, and compares it with the baseline on development tasks. Compare surviving proposals and manual controls together on the locked selection plan. Inspect `change.patch`, build logs and trial evidence before adopting any change. Never merge automatically.

`gepa_optimize.py --plan plan.json --calibration artifacts/calibration --out artifacts/gepa --reflection-model MODEL` proposes prompt and profile changes. Choose a reflection endpoint approved to receive development examples. It receives development prompts and measured outcomes. Both repeatedly sampled pools contain only development IDs. The adapter uses measured success and provider tokens, limits edits to prompts, turn count and navigation, and writes a proposal for independent selection. The validation set stays out of this loop. Reserve separate budgets for calibration, search, selection and private review.

The controller reserves attempts before launching workers. Reuse the same plan and output to resume a campaign. An interrupted attempt with unknown spend cannot support a decision. Only infrastructure-invalid and interrupted attempts can retry within `retries` and `max_trials`. Each proposal has its own timeout and token allowance. Selection and confirmation have distinct trial ledgers. The meter counts provider input plus completion tokens across all calls, including failures and retries. It blocks further calls after the limit. A request in flight can overshoot and invalidate the comparison. Use the provider's own quota for a hard billing ceiling. Missing usage differs from measured zero. Trace counts are diagnostic.

The scorecard reports first-attempt success across repeats, the fraction of tasks passing all repeats, tokens per attempt and per success, total tokens, task losses and uncertainty. Average tasks within each family and weight families equally. The quality objective requires higher success with no increase in either weighted or total tokens. The tokens objective requires lower weighted cost with preserved quality. A measured task loss blocks selection. Small panels can nominate candidates but cannot establish generalization.

Paired differences use conservative two-sided Hoeffding bounds across independent families, with a simultaneous error allowance divided across arms, panels, endpoints and protected cases. Protected task bounds use independent repeats. A correlated workload weakens these assumptions. Identical observed success on a protected task generally leaves uncertainty at a zero degradation margin. The default therefore retains the incumbent even when no loss was observed. Report observed ties separately. Do not tune margins after seeing results.

### Private confirmation

Use a separate controller identity. Pin the winning selection run digest from `report.json` in a private manifest containing `{"selection":"<digest>","tasks":[{"folder":"case01","family":"unseen-project"}]}`. Keep all batch manifests under the same private parent for the consumption registry. Use isolated workers, at least three repeats, a milestone and a retention panel. Size `max_trials` for each phase before starting. For a search that generated a selection plan, run from `eval-train` with the same artifact paths.

```bash
python3 run_eval.py campaign --plan artifacts/search/selection.json --out artifacts/search/selection --confirm /private/evaluator/batch.json
```

The controller verifies the stored selection evidence, locks one finalist and consumes the private cases. Detailed results stay under the private parent in `.reports`. A second invocation can resume that same run. Retire any revealed case before using it for repair. A review recommendation requires supported improvement against both references, complete usage and resolved retention outcomes. The incumbent digest is the rollback target. Rebuilding or rebasing changes the evidence required.
