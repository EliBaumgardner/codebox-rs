# Improving CodeBox across generations

December 17, 2026. Implementation plan `rrsi-multigen-plan-20261217`. This extends stages 3 through 6 of the [six-stage run plan](rrsi-run-plan.md). It records proposed work. The [current decisions](decisions.md) govern execution. No change to the installed evaluator, parent, live hold, private work, spending authority or release policy.

## What counts as success

An engineer should get more correct first-attempt C++ repairs on unfamiliar repositories for the same total search allowance. A generation is one proposal and evaluation round. The parent is the version the next edit starts from. H0 is the frozen starting version.

**One binding development decision per candidate.** If the candidate passes the proposed rule, immediately use it as the next parent in the recursive experiment. Keep the previous executable and evidence for recovery. Compare the change with the current parent. Use H0 and comparable earlier results to detect accumulated damage. Production stays separate.

The main outcome is the family-weighted verified success rate of the locked final harness on untouched work. Give each independent engineering family equal weight and average its assigned independent first attempts. Count missing edits and incorrect edits as failures. Report both separately. Invalid evidence blocks a positive conclusion. Keep every search in the accounting. Use H0 for a valid run with no eligible finalist. Report interruptions and unknown charges separately and bound their possible impact.

Distinguish three claims on the same matched work.

1. **Transfer.** Does the final harness beat H0?
2. **Recursion.** Does it also beat a search that always edits H0 with equal history, opportunities and resources? Require two distinct confirmed edits in the finalist's ancestry. A temporary experiment earns no ancestry credit.
3. **Selection.** Does the new policy beat the strict paired policy with inheritance, or satisfy a separately declared efficiency objective? An efficiency win alone cannot establish better quality.

Use whole independent searches as the replication unit. Report uncertainty over paired searches and over families within searches. Plot the final and intermediate change from H0, losses by area, protected failures, verified repairs per million tokens, actual charges and elapsed time. Keep intermediate audit results hidden from the proposer and from finalist selection. Reserve their cost in advance. If unavailable, report only measured checkpoints. A peak development score cannot substitute for the locked final outcome.

## Starting evidence and design constraints

Read the active PC at `codebox@llm-server:/home/codebox/src/codebox-rs`. Run `python3 -B scripts/evaluation-context.py --check` and inspect `--json`, new sessions, deployment pointers and source fingerprints before starting or resuming. Resolve alerts. Paths below are relative to the active PC's `eval-train/`. The December 17 Mac recovery evidence is under `docs/rrsi-winner-2026-12-17/eval-train/`.

- `results/2026-12-17-winner.md` and its JSON establish 1,734/2,000 simulated independent acceptances of a preselected five-point gain and 67/2,000 unchanged acceptances through the controller. The early screen was scripted. This exceeded the independent 60% objective. The ordinary comparison still passed 17.2% and 21.9% of hidden five-point area losses with uniform weights. Fourfold spending reduced those observed rates below 2%. Neither result measures accumulated live quality.
- `results/winner-study/first-parent.json` has 71 statistical signals, 42 also clearing common quality and zero first confirmations in 20,000 modeled broad gains under the primary strict replay. Its first comparison had 12 fresh families. The independent study had 258 primary families. Changing only the price rule cannot recover the missing statistical signals.
- `guide/winner-study.md`, `rrsi/winner_native.py::load` and `rrsi/study.py::preflight` imply 258 primary + 70 protected + six possible rechecks of 78 = 796 families reserved, with 406 used if one recheck runs. That is 2,436 assignments for two versions, or a 487.2 million token reservation at 200,000 per assignment, before other work. Under the old 2,592-assignment four-lane example, 12 such comparisons alone would need 29,232 assignments. Resampling 45 exposed families cannot supply the independent workload.
- Keep verified delivery and supplemental grading. Preserve the closed generated-edit diagnostic, the independent evaluator, Luna recheck, deduplicating development build requirements and signed sequence 1. Reuse compatible evidence. No recurring manual winner. The signed release is distinct from the development build.

## Execution order

### 1. Make the baseline reproducible and price the experiment

Start in a separate development snapshot of the active PC working tree. Preserve uncommitted work and record source and environment digests. Check disk, memory and retained artifacts before allocating work. Restore only authorized development inputs from the archives. Use the existing replay, positive controls, winner-study and selector operators on compatible frozen code. Verify archived totals against their records. Do not dispatch inference, reopen closed runs or read private answers.

Add a versioned offline manifest and validator in `rrsi/study.py`. Record code, parent, scoring, editable windows, cost model, seeds, scenario, horizon, lane set, family partition, risk limits, tuning budget, analyses and stop rules. Pin the active controller and control data separately from the historical references. Preserve the V2 schema and journal reader. Changed inputs start a new study.

Implement a preflight report before tuning. Price solver calls, proposals, controls, repeat blocks, rechecks, reference builds, fallback, independent assessment and replication. Count distinct families reserved and retired, worst authorized spend and estimated realized spend separately. Compute the smallest attainable paired probability for each proposed block and the available exposure to its target failure. Eliminate impossible allocations before scoring. If current task supply or prices are unknown, report a feasibility range and keep live admission closed.

**Exit.** A frozen baseline replay, a cost and family inventory, and a failing regression test for a candidate that beats H0 yet loses to its parent. For example, 70%, 78% and 75% for H0, parent and candidate. The test must still reject the last edit when its gain over H0 is convincing.

### 2. Implement a shared round decision behind an offline switch

Add a pure decision function in a proposed `rrsi/parent_policy.py`. Call it from both `rrsi/controller.py::evolve` and `rrsi/simulation.py::trial`. Reuse the verified grading, matched family comparisons and efficiency arithmetic. Parameterize the reference and error allowance instead of invoking the end-of-study H0 comparison once per round. Preserve `winner_native.conclude` as the independent diagnostic. Keep `selection.advance` as the sole parent transition. No default or live routing changes.

| Evidence | Action |
|---|---|
| Invalid grade, missing receipt, unknown spend, unauthorized diff, overlap or exhausted hard limit | Stop and retain the last confirmed state. Reconcile the journal before any authorized resume. |
| Protected regression, established harm or unacceptable cost | Reject and record the mechanism. No exploratory continuation. |
| Unresolved evidence with a preplanned balanced block remaining | Collect that block under the same candidate hash and reserved allowance. No replacement or unplanned look. |
| Still inconclusive | Keep the parent. Only the proposed one-follow-up policy may try one follow-up within its existing restrictions. |
| All gain, retention and cost conditions met | Journal one acceptance. In the recursive lane advance immediately. In the fixed lane retain H0 as edit base and save the eligible candidate for identical finalist selection. |

Use current-parent paired improvement, the existing two-point planning floor, protected checks, a historical floor measured on comparable work and a cumulative check against H0. Retain absolute limits. Compare tokens per verified repair including failed attempts on the matched decisive panel. Trace both older total-token vetoes so the challenger does not accidentally inherit a second veto. Account for every assignment in total study cost.

Keep all six areas visible. Compare the existing weakest-area recheck against prespecified balanced allocation and additional evidence for uncertain areas. For critical capabilities require affirmative evidence that loss stays within a prespecified acceptable margin. A five-point injected harm is a stress test, not an allowable loss. Derive candidate margins from concrete failures, existing protections and user impact before scoring. Where no acceptable loss is established, report sensitivity across assumptions and withhold that safety claim. Do not drop a difficult area after scoring.

Allocate the study error allowance across binding comparisons and interim looks. Use simple prescheduled spending as the first implementation. Check sign symmetry and clustered, offsetting gains and losses. A single comparison's nominal 5% test cannot be applied afresh indefinitely. Earlier screening may eliminate candidates on hard failures. A noisy preliminary quality result must not independently veto the same predeclared confirmation. Retire fresh deciding work after use.

**Exit.** Identical receipts yield identical choices, state, costs and reasons on scripted native and simulated paths. A temporary edit never chains through another temporary edit. Evaluate the combined change against its last confirmed parent. Verify accept A, reject B, restart, build C on A, plus no acceptance, tampered evidence, invalid cost, stale grades and no duplicate billing.

### 3. Compare three policies without buying inference

Keep strict paired as control. Test immediate promotion and the identical decision with one reversible follow-up. Compare control plus one challenger at a time under the same total ceiling. Use the same opportunity stream during screening. Include both recursive and fixed-base counterparts. Count all comparisons when choosing between challengers. Take at most one locked challenger into independent qualification.

Fix an evaluation mismatch first. `simulation.trial` currently reports the last recursive parent and the best fixed-base version. Retain these diagnostics. Add the same validation-based finalist selection and H0 fallback for both modes, mirroring `controller.conclude`. Keep simulator truth and untouched outcomes inaccessible to both selectors. Report last-parent quality too, so a strong earlier finalist cannot conceal later damage.

First use identical frozen opportunities to isolate erroneous decisions. Then allow different descendants conditional on the chosen parent. Model no useful proposals, rare improvements, enabling combinations, saturation and interference. Stress broad and localized gains of 1, 2, 5 and 10 points, wrong target selection, no change, drift, hidden loss in each area, intermittent protected harm, cumulative small losses, benchmark overfitting, missing edits, cost creep, overruns and interrupted receipts. Use both archived triple and individual-draw models plus adverse alternatives. Preserve correlated charges, outcomes and order. Report clipped effects and estimate benefit over equal-cost extra inference.

**Exit.** Produce per-round reasons and per-search outcomes for common seeds. Report the contribution of proposal availability, exposure, grading, power, safety, price and exhausted budget. Validate attribution with matched one-factor comparisons. An infeasible policy gets a documented hold even when its score is high.

### 4. Run a bounded autonomous refinement loop

Add a proposed offline-only `rrsi refine` operation in `rrsi/__main__.py` backed by `rrsi/refine.py`. It must work with no builder, provider credentials, release access or private manifest. Use `rrsi/lineage.py` and immutable output folders outside the working tree. Record a manifest, evidence hashes, run journal, per-policy summaries, budget balance, hold reasons and next action. Resume only exact matches with reconciled reservations. An interrupted call with unknown outcome cannot be retried as a fresh assignment.

Begin with the existing 256-start development scale per scenario and generator at three rounds. Use it for debugging and eliminating infeasible proposals only. Before scoring, bound the iteration by the smaller of available resources and the frozen development allocation. Give each policy equal tuning opportunities. Run one baseline pass, then at most one matched revision per failure type below in this first development cycle. Skip a change if its predicted failure is absent.

| Observed failure | Next controlled change | Evidence that ends that direction |
|---|---|---|
| No proposed edit can influence the observed failure | Audit when the changed instruction is read, identify reachable misses and check grader sensitivity. Hold the decision rule fixed. | The problem occurs before the allowed edit, or even perfect recovery of eligible misses cannot produce the claimed gain. |
| Useful changes disappear before confirmation | Move a fixed share of cheap screening work to the locked parent comparison. Compare fresh families with extra repeats. | Matched searches show no improvement in final unfamiliar-work quality or the resource requirement is infeasible. |
| Accepted edits harm an area or lose capabilities gradually | Compare prespecified recheck allocations and cumulative checks against the same controls. | Risk remains above limits or the added checks prevent worthwhile gains at the available budget. |
| Quality improves only with higher spend | Match actual charge and compare with H0 given the same extra inference. Count all failed attempts. | The advantage disappears at matched spend or violates absolute limits. |
| One temporary step produces more activity | Remove that step alone and compare final quality, harmful branches and cost. | No replicated advantage over immediate promotion alone. Prefer the simpler policy. |
| Each isolated change looks good but later versions stagnate | Compare inherited edits, their removal where buildable, and fixed-base proposals. Inspect interaction and exposure. | The effect disappears on new work or the same result is attainable without inheritance. |

For each iteration, recover the latest decisions, inspect one actual success, failure and counterexample, review relevant external work, then write the prediction, competing explanation, single change, failure criterion and seed range before scoring. Keep matched controls within the iteration. Use fresh development seeds for the next comparison. Record failed ideas so they are not retried without new evidence.

Discard unsafe, infeasible or dominated variants. Rank survivors by paired final verified quality at equal allowance, then actual cost and simplicity when evidence is indistinguishable. Test the survivor at longer horizons before locking. Stop when the registered alternatives or resources are exhausted, the next change lacks a falsifiable rationale, or one design is ready for independent qualification. A hold includes the limiting condition and the smallest evidence that would change it. Never optimize by lowering the safety target or repeatedly reopening final seeds.

### 5. Qualify the locked procedure

Update the proposed offline report in `rrsi/qualification.py` and keep existing live verification intact. Use fresh independent seed ranges for locked comparison and replication. Apply simultaneous uncertainty bounds across the relevant policies, scenarios, horizons and planned looks. Recompute the multiplicity correction when the experiment changes. Preserve the existing final scale of 10,000 searches per scenario and horizon at 3, 10, 25, 50 and 100 rounds. Development failures can stop early. Partial coverage cannot pass.

- Keep the existing minimum 80% lower confidence bound for accepting the designated cost-neutral five-point opportunity in target and alternative scenarios, and maximum 5% upper bound on any false advance under null and drift. Preserve protected and expensive veto scenarios. Measure the whole study including all lanes.
- Additionally test the proposed 5% upper bound on any unsafe acceptance under mixed, hidden and cumulative harm, with harm definitions fixed before scoring. Report harmful temporary branches separately. A sensitivity win cannot compensate for a failed safety condition.
- Require replicated, meaningful end-of-search improvement at matched resources. Bind the original useful-effect, noninferiority and savings settings to the manifest. Report both control and H0 comparisons. If intervals remain inconclusive, label the result inconclusive.
- V2 requires the paired control to qualify before selecting a challenger. If only a challenger passes, publish its evidence and the exact entry conflict. Keep live admission closed. Evaluate any alternative entry policy as a separate versioned decision. The offline loop cannot grant itself authority.

Before reporting, run focused controller, selector, simulation, readiness, stability, winner, positive-control and new refinement tests, then the full evaluator suite. Check the real runner command against its CLI help. Verify an unchanged replay, exact boundary arithmetic, reproducible resume, protected veto, no private data exposure and zero provider calls on invalid admission. Run the repository Rust and boundary checks for harness changes. Preserve the evidence and reopening condition in the guide and active PC log. Recheck the full context and mirror the record to the Mac.

### 6. Improve the actual harness once entry is satisfied

On the isolated PC builder reproduce the current deduplicating H0 twice. Verify the exact Luna profile, receipts, independent graders, valid and malformed controls, unchanged variation, exposure, timing and charges. Refresh only affected evidence. Requalify if the actual tolerance, model, workload or costs invalidate the locked assumptions. Require disjoint real families, sufficient space and an approved study-specific reservation before inference. Use the documented operator sequence in the active `guide/rrsi.md`. A passed simulation alone does not open a pilot.

For the proposed three-round pilot, select a recurring C++ failure from permitted feedback before each round. For example, a callback copy can lose state while passing the public example. Check whether the candidate can influence the relevant decision, identify an independent state-ownership test and predict the effect. Keep exposed examples diagnostic. Ask for one testable Rust edit in the permitted transcript, tool description or observation rendering region. Inspect the diff, build and grade in isolation. Reveal only allowed development feedback. Keep the model, proposer, effort, tools, ceilings and task mix matched. Save the hypothesis, actual exposure, edit, negative results and cost before generating the next proposal.

Run the recursive and fixed-base counterparts with equal opportunities. Use the qualified control alone if no challenger qualifies and make no selector superiority claim. Lock one finalist per lane by the same validation rule. Compare on untouched C++ work only under research authority, inspect dependent edits and replicate with independent proposals and fresh families. Three rounds can show accumulation. Longer independent runs must establish sustained benefit. If the benefit vanishes on unfamiliar work, keep H0 and investigate the earliest failed assumption. Release requires its own review.

## Research behind the choices

- [RRSI, sections 3–4 and appendices D–F](https://arxiv.org/html/2609.24972v3) and the [released selector](https://github.com/google-research/rrsi/blob/main/rrsi/selection.py) support a single update, a historical floor and proposal discipline. The [public trajectory](https://regularized-rsi.com/) used a different Opus tolerance from the paper. Measure CodeBox's own variation.
- [Rethinking harness evaluation](https://arxiv.org/abs/2607.12227) and [Harness-Delta Attribution](https://arxiv.org/abs/2610.22466) motivate a matched extra-inference baseline and untouched transfer work. [Model and harness interaction](https://arxiv.org/abs/2605.30621) motivates checking whether the solver uses the edit.
- [Multiple-metric decisions](https://arxiv.org/abs/2402.11609) distinguish establishing acceptable retention from simply missing a regression. [Online familywise error control](https://arxiv.org/abs/1910.04900) and [test reuse](https://www.mlbenchmarks.org/05-test-set-reuse.html) explain the separate risks of repeated decisions and feedback leakage.
