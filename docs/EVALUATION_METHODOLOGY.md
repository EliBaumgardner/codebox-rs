# Evaluation Methodology & Interpretation Protocol (`codebox-rs`)

- **Last Updated:** 2026-12-12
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

### Calibration before search

The [local C++ experiment](../ongoing-issues/cpp-evaluator-at-floor.md) records the initial comparison, failures and open limitations.

Use `python3 run_eval.py calibrate --plan plan.json --out artifacts/calibration`. The [diagnostic example](../eval-train/calibration.example.json) runs one repeat. Set a real revision, repeat count and trial budget before collecting search evidence. A run uses three arms on every development and retention case, with no retries. Keep single-turn and session plans separate. A session must pass its checkpoints and preserve prior behavior in the final tests.

1. Establish that the untouched fixture fails and its reference passes. Reject unchanged submissions. Replay known scoring examples for useful and efficient changes, ties, a cheaper failure, masked regressions, retention losses, excess cost and missing usage. Their costs are synthetic. They cannot establish model sensitivity.
2. Freeze one manual candidate, the incumbent and an identical copy of the incumbent. The controller randomizes order, excludes validation and regrades recorded submissions. It checks provider counts against the wire ledger. The positive index records actual passing retention trials, their fixture and binary hashes, submission digest and cost. It never promotes validation examples or reference answers to observed successes.
3. Require three or more repetitions, stable baseline success on development, at least one retention case solved every time by all three arms, and a useful development gain under both token ceilings. Fail closed on losses, an eligible identical control, incomplete evidence or grader disagreement. A token-only win requires solved work.
4. For each development family sum the task improvements on the chosen endpoint minus absolute same-build variation. Count positive versus negative margins, ignoring ties. Use the upper binomial tail under equally likely signs at the smaller of 0.05 and the planned alpha. Five wins without losses give 0.03125. This is a conservative readiness screen under independent families and exchangeable runs. Shared failures, selected examples, repeated screening or drift can defeat those assumptions. It supplies no release guarantee.
5. Both search entry points recompute readiness from the frozen evidence before proposing anything. Replacing the model, evaluator, image, profiles, development fixtures or binaries requires new calibration. A changed validation pool must remain private and independent of development. Controller files require independent access control. Hashes alone do not make records tamper-proof.

Keep end-to-end routing separate from a fixed-code-mode experiment. A write permission does not guarantee code-mode tool selection. A coding request routed to chat counts as an end-to-end failure. Check the recorded policy and actual tool calls. Record the model template and generation limits. A plan can request `max_output_tokens` per response in addition to the episode cap. Check that the provider honors it.

The approach follows [EvalPlus](https://arxiv.org/abs/2305.01210) on testing beyond easy positives, [tau-bench](https://arxiv.org/abs/2406.12045) on repeated task reliability and [adaptive holdout research](https://arxiv.org/abs/1506.02629) on limiting feedback from selection data. These design choices apply to a black-box search over discrete edits. There is no differentiable path from the independent compiler verdict to the model weights.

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
