# Running CodeBox RRSI and comparing selection strategies

December 16, 2026. Plan `rrsi-selector-study-20261216`. **Design record.** See [the implementation and measured hold](../results/2026-12-16-rrsi-v2.md) and [operator guide](rrsi.md). Live search remains gated.

**Keep the paired permutation test as the control.** Compare five strategies offline. Take at most one qualified challenger into a bounded live comparison. The decision is whether the challenger produces more verified repairs on unfamiliar C++ work under the same total search budget and risk limits. An increase in the number of accepted edits is insufficient.

This extends the [entry migration](rrsi-entry-plan.md), especially its repeated-search validation. The [current operating guide](rrsi.md) describes what the software executes today. The plan preserves the decision to reuse compatible measurements, the native duplicate-read option, independent grading, the production hold and signed release review.

## Starting evidence and unresolved questions

- The [paired adapter study](paired-result.md) detected 99 versus 118 passes in 144 assignments per arm. The 45.2% increase in reported tokens withheld nomination. Replay this as a real quality signal with a cost hold. The result belongs to that adapter and workload.
- The [paired validation](paired-screen.md) estimated roughly 36% detection of a five-point gain with the standard schedule and 87% with the longer schedule. The longer schedule permits far more trials. Compare under equal total budgets before choosing either.
- The [RRSI diagnostic](../results/2026-12-16-rrsi.md) found about 28% detection in one three-draw comparison with a six-comparison allowance and a requested ten-point gain clipped at the ceiling. The quoted rate says nothing about the probability of a false advance over a whole search. The live recursive path uses a fixed look on fresh families. The earlier adapter experiment used planned interim looks.
- At review, the PC working source differed from the December 16 snapshot beginning `c94a6c84` in five Rust inputs, including `read_references.rs`, `kernel_recovery.rs` and `kernel_run.rs`. The controller digest also changed. Build from the active PC working source at launch. Audit duplicate reads separately from restart-read retention. The latter remains off in this comparison.

## 1. Define the experiment before changing the selector

**Deliverable.** Add a versioned `study.json` schema and validate it in `rrsi/controller.py::load`. Freeze the model request, effort, provider identity where observable, CLI, proposer, worker image, editable source regions, starting build H0, graders, task splits, seeds, candidate counts, timing and budget ceilings. Retain the current three Rust rendering functions as the first edit scope so that changing the search space cannot explain a result.

Keep the original failure examples for development only. Group related repairs by the engineering decision before splitting. Reserve disjoint common development, round-specific comparisons, protected retention, validation, private research and independent release families. Examples of mechanisms worth testing include delivery after tool feedback and incorrect state across callbacks. Use the [sampling procedure](sampling.md). Exclude exposed repairs and the two saturated exercise sets from fresh work.

**Primary outcome.** At a fixed total search allowance, measure the difference in family-weighted verified first-attempt success between the two locked recursive finalists on unseen work. Use H0 when a search produces no validated finalist. Report actual tokens, elapsed time, build time, solved work per token, answered passes, wrong edits, missing edits, invalid evidence, every protected regression and cost per verified repair. A missing edit is an unsuccessful assignment. An unresolved receipt or grade blocks a positive decision.

Set the minimum worthwhile difference between strategies and the acceptable quality loss for a cost-saving claim before seeing comparison data. Treat 5% maximum probability of any false parent advance per study and 80% detection of a sustained five-point gain as **proposed design targets**. Define the latter scenario as a cost-neutral five-point improvement available to a prespecified parent comparison, measured by its acceptance probability. Report whole-search discovery separately. These are planning targets pending verification. The two-point threshold in the current rule is a different quantity.

## 2. Implement five interchangeable policies

Add `rrsi/selectors/` with one interface. Each policy receives the same permitted paired observations, remaining allocation and prior development history. It returns reject, request another balanced block, or nominate, with a reason and evidence digest. Only `rrsi/selection.py::advance` may change the parent. Version and record every choice in `rrsi/lineage.py`.

| Policy | Implementation | What the comparison isolates |
|---|---|---|
| Paired permutation control | Wrap the current fixed-look `selection.compare` and `paired.rule.assess` unchanged. Reproduce historical sequential schedules as separate diagnostics. | Current decision at the same candidate budget |
| Sequential paired test | Use the same family statistic at prespecified balanced looks, allocating error across looks and planned proposals. Stop for harm, futility or sufficient evidence. | Whether extra sampling only on unresolved comparisons improves decisions per token |
| Hierarchical Bayesian model | Model paired passes by family with varying baseline difficulty and candidate effect. Freeze priors using development data only. Check calibration, prior sensitivity and fit before using posterior benefit and harm probabilities. | Whether sharing evidence across families improves sensitivity to small gains |
| Noise-tolerant exploration | Estimate variation from unchanged H0 pairs. Explore near-ties above the historical floor in a bounded sandbox. Keep the confirmed parent intact until an independent gain check passes. Count exploratory steps and their costs. | Whether exploring uncertain edits unlocks useful descendants |
| Hybrid | Use a low-cost Bayesian screen to discard weak proposals. Confirm survivors with a paired test on a fresh block excluded from screening. Charge both steps. | Whether screening saves enough calls to fund stronger confirmation |

All policies share immutable grade, safety, spend, protected-task and historical-floor checks. Track how often those common checks stop a candidate before the selector sees it. If they dominate missed improvements, report that limitation separately. Do not weaken them to help one strategy. Keep uncertain exploration distinct from acceptance. Tune sampling schedules, priors, posterior cutoffs, exploration limits and futility rules on separate development seeds with the same tuning budget for each strategy. Lock them before validation.

**Exit test.** Each policy passes the same contract tests for ties, obvious gains, harm, protected losses, missing receipts, unknown cost, repeated calls and exhausted budgets. Run archived identical-build comparisons in both directions and recover the observed adapter gain and cost hold. A simulated win cannot authorize live work.

## 3. Compare complete searches offline

Extend `rrsi/planning.py::replay` with a separate `rrsi/simulation.py`. Drive the real controller transitions with simulated trial and build providers. Keep the original single-comparison diagnostic reproducible.

1. **Isolate the selector.** Feed all policies the same frozen candidate pool and matched outcomes. Replay the historical controls without treating unobserved candidate results as real. Use simulated known effects to measure missed gains, wrong selections and false advances.
2. **Test recursion.** Once policies choose different parents, their descendants will differ. Use common seeds, shared task difficulty and equivalent proposal opportunities conditional on the parent. Include enabling edits, interactions, cost creep, hidden regressions, benchmark-specific gains and drift. A simulator-only record tracks true quality on unseen tasks. The selector never sees it.
3. **Stress the design.** Simulate effects of −10, −2, 0, +1, +2, +5 and +10 percentage points, plus a five-point gain costing 30% more and a five-point gain hiding protected harm. Include clustered failures, provider drift, invalid trials, broad versus concentrated effects and repeated small losses. Preserve within-family repeats and order effects. Report realized gains after ceiling clipping.
4. **Test horizons of 10, 25, 50 and 100 generations.** These are offline scenarios. The current live loader allows 2–50 blocks. Include the proposed shorter pilot horizon too. Start with a small software check, then target 10,000 independent simulated searches per scenario and horizon using a shared seed schedule across strategies. Reserve independent final seeds and alternative data-generating assumptions. Report Monte Carlo uncertainty and actual completed counts.
5. **Measure whole-study outcomes.** Count any false advance under a null search, harmful advances in mixed searches, five-point detection, discovery of smaller gains, true final quality, difference from the best available candidate, cost, interruptions and zero-acceptance searches. Include all unsuccessful proposals and retries. Use uncertainty bounds on risk and detection. Freeze the comparison and multiplicity procedure before opening final seeds. For the proposed risk and sensitivity targets, require the upper confidence bound for false advances to be at most 5% and the lower bound for detection to reach 80% under the preregistered scenarios. Count a null or harmful parent change anywhere in a null search as a false advance. Report uncertainty for paired differences between strategies on the same seeds.

**Exit test.** Produce `selector-report.json` and `qualification.json` with control results, uncertainty, cost curves, sensitivity to assumptions and explicit pass or hold reasons. Prefer the simplest eligible policy. Keep the paired control if no challenger demonstrates an advantage. If none meets the required operating limits, stop and identify the failed condition. An offline challenger earns a live comparison only.

## 4. Finish entry migration and verify the current build

Implement [entry steps 3 and 4](rrsi-entry-plan.md#3-verify-the-current-root-without-a-manual-winner) in `rrsi/snapshot.py`, `rrsi/readiness.py`, `rrsi/qualification.py`, `rrsi/controller.py`, `eval_suite/campaign.py`, `rrsi/__main__.py` and `drive_rrsi.py`. Preserve the historical replay path. Replace all new-run dependencies on the manual probe, including the CLI arguments, required arm set, snapshot checks, calibration report and response-ID ledger.

Build H0 twice from the frozen source. Check hashes, exact CLI request, cost receipts, independent grades, valid and malformed controls, duplicate-read and no-duplicate controls. Use Luna Low with `--deduplicate-reads` for H0 and all descendants. Reuse valid historical evaluator evidence. Refresh only affected measurements, including a bounded unchanged-build comparison when the root or transport has changed. The unchanged control estimates variation. A new manual winner is unnecessary.

Split preflight into development, research and release decisions. Insufficient release power holds deployment. It should not bar a qualified development-only search. A research run must be able to complete its prespecified independent comparison. Bind the plan, qualification and root-check digests to the first journal event. Prevent changes in selector, budget, evidence or source from resuming the same study.

**Exit test.** Recover A, reject B, resume after interruption, then build C on A. Verify the fixed-base counterpart sees H0, no duplicate billing occurs and neither lane sees private answers. Repeat with zero acceptances. Require zero proposer calls on invalid readiness. A successful research-only result must leave production unchanged.

## 5. Run the first bounded live study

**Proposed pilot.** Begin with three rounds per lane as the first design to price and simulate. Increase or redesign it before launch if it cannot answer the question. Three rounds allow a second accepted change after one rejection. They cannot establish sustained improvement. Keep production off the experiment.

Use a matched two-by-two design when a challenger qualifies. Each strategy runs once with accepted edits inherited and once from the fixed H0 source with its own full history. If only the paired control qualifies, run its two lanes and make no selector superiority claim. Extend `controller.py::evolve`, `preflight` and `finalize` to enumerate lanes from the manifest. Replace hard-coded two-lane budgets, comparison counts and finalist slots. Track the actual number of planned decisions and interim looks. Do not reuse the two-lane error allowance unmodified.

- **Same opportunity.** Give lanes the same proposer, model, initial evidence, feedback access, task mix, maximum calls, total tokens, wall time and build resources. Interleave runs to limit provider drift. Use the same fresh families across matched lanes within a round, freeze candidates before revealing results and retire that block before another proposal. Keep histories private to each lane.
- **One round.** Select a recurring development failure, record a falsifiable hypothesis, generate one allowed Rust change, reject leakage, rebuild and test in isolation. Compare the child to H0, its parent and the running best on common work. Apply the assigned policy on fresh paired evidence. Record the decision, receipts, failed experiments and updated parent. Store every intermediate look. Never replace a lost trial or grant extra calls to a losing strategy.
- **Budget.** With the present four-way common comparison, L lanes, R rounds, D common tasks including retention, F fresh families per round and K repeats per arm, the fixed schedule reserves `L × R × K × (4D + 2F)` solver assignments before validation. Four lanes, three rounds, twelve common tasks, twelve fresh families and three repeats would cost 2,592 assignments. This illustrates scale only. Price adaptive policies at their allowed maximum and report realized spend. Reserve root checks, proposals, builds, ablations, validation, private research and replication separately. Equal ceilings do not imply equal actual cost.
- **Stop conditions.** Check available RAM, scratch and retained storage against measured peaks before building. At review the PC reported about 1.8 GB free on its root filesystem. Halt on drift, invalid grading, uncertain spend, safety failures, exhausted limits or insufficient fresh families. Save the reason and the last reproducible state. Do not count a stopped run as a clean loss or quietly exclude it.

### Operator sequence to implement

Expose the following operations through `run_eval.py rrsi` and the Mac operator driver. Only the existing [runbook](rrsi.md) describes executable commands today.

| Proposed operation | Required output |
|---|---|
| `replay` and `compare-selectors` | Archived controls, full-search simulations, comparison report and qualification evidence |
| `freeze` and `check-root` | Reproducible source and binary, matched control evidence, tolerance and a cost ledger |
| `plan` | Study ID, selected lanes, exact family allocation, power checks, resource reservations and separate holds |
| `run` and `resume` | Verified lineage, all outcomes, budgets and immutable candidate artifacts |
| `confirm` and `report` | Locked finalists, independent comparisons, uncertainty and a decision for each claim |

One authorized invocation should complete all supported stages automatically within the frozen budget. It must print the specific hold if a condition fails. Keep private outputs on the evaluator and publish only permitted summaries.

## 6. Decide what the results justify

Lock one finalist per lane on validation before opening the research set. Include H0 as a shared reference. Compare the recursive challenger with recursive permutation selection first. Compare each recursive lane with its own fixed-base lane to isolate inheritance. Compare the winner with H0 to establish transfer. Predeclare primary and secondary comparisons and account for multiple looks. Use an independent, fixed paired analysis for final scoring regardless of which strategy selected a finalist.

Repeat whole searches with independent proposal seeds and new families. Size replications from the offline variance estimates. Treat the search run as the unit for claims about strategies and preserve family pairing within runs. Do not count many solver draws from one lucky search as independent searches. Keep an untouched replication for any policy change prompted by the pilot.

| Evidence | Decision |
|---|---|
| Challenger exceeds the prespecified useful improvement with adequate uncertainty bounds, within cost and risk limits, and replicates | Adopt it for development selection under the tested protocol |
| Challenger establishes prespecified noninferiority and meaningful cost savings | Adopt for the efficiency objective only |
| Difference is uncertain or the advantage disappears on unfamiliar work | Retain the qualified control and report uncertainty |
| Both strategies fail the risk or sensitivity requirements | Hold search and revise the failed component under a new study ID |

No live winner is assumed. A passing scripted test demonstrates software behavior. Two real inherited improvements demonstrate accumulation. Independent comparisons establish whether that accumulation is useful. Deployment remains a [separate production decision](promotion.md) with private release evidence, canary, recovery and signed review.

## Verification and handoff

Add `tests/test_rrsi_selectors.py`, `tests/test_rrsi_simulation.py` and `tests/test_rrsi_readiness.py`. Extend `tests/test_rrsi.py` for four lanes, delayed outcomes, private-set reuse, exploratory branches, ablations, cost reconciliation, deterministic replay and rejection of an altered study. Run the focused suites, then full evaluator and Rust checks. Save manifests, source and binary hashes, decisions, simulation code, seed lists and reports beside each study. Publish the result and reopening conditions in [current decisions](decisions.md) and the [PC log](../evaluation_decisions.json).

The first code change should extract the paired control and prove it returns the same decisions on the same records. The first new model call should wait for a qualified design and a specific missing measurement.
