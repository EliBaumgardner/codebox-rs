# Implementing evidence-based entry into CodeBox RRSI

December 16, 2026. Decision `rrsi-search-entry-v2-20261216`. See [the version 2 implementation and remaining holds](../results/2026-12-16-rrsi-v2.md). This document records the original design.

**Run sequence.** The [updated RRSI implementation plan](rrsi-run-plan.md) expands steps 2 and 5 into a matched selector study and a conditional live pilot. It retains the entry correction and adds no run authorization.

**Start with the evidence we already have.** A new starting harness should be eligible for a bounded development search without a human having to invent a better version first. The proposed entry check must establish that the evaluator can detect useful changes under repeated search and that the current harness can be measured reliably. A candidate earns its place as the next parent in a separate comparison. Production still requires independent evidence and review.

This plan updates the entry requirement in [the previous controller decision](decisions.md) and [the operating guide](rrsi.md). It leaves earlier study results, release rules, fixed-base historical replay and GEPA intact. No live search is authorized by this document.

## What we know

- The [Luna inventory](luna-cli2.md) has 432 assigned sessions and 45 complete families. The old rule subtracts each family's absolute difference between two unchanged builds from its candidate gain. On `console_calls`, 3/3 compared with 1/3 turns an identical 3/3 candidate into a loss of two. Even perfect outcomes produced 11 positive, nine negative and 25 zero margins, with a best tail of 0.4119. Preserve that calculation as a regression example.
- The [paired screen](paired-screen.md) recognized the hypothetical perfect improvement and did not call either orientation of the unchanged copies a win. The [measured intervention](paired-result.md) raised passes from 99/144 to 118/144 with a one-sided probability of 0.00222 at the first planned look. It also used 45.2% more reported tokens. There were five declining families and three reference overruns per arm. Preserve both the quality signal and the cost hold. The change was in a CLI adapter on a shared binary.
- The [native verification](../results/2026-12-16-rrsi.md) demonstrated reproducible builds, scripted inheritance and 2,642 fewer bytes on an eligible duplicate read. That is evidence of execution. The native root still needs its own cost and variation information where existing measurements are incompatible. The later [local delivery diagnostic](token-optimization.md#delivery-diagnostic) concerns a separate model and transport.

The older fixed-panel estimates cannot establish the false acceptance rate of a multi-generation search. In the saved planning diagnostic a requested ten-point increase produced a signal in 560 and 559 of 2,000 simulated single comparisons with a six-comparison allowance. This is the strongest reason to simulate the actual procedure before buying additional trials.

## Decision boundaries

| Decision | Evidence required | Consequence of failure |
|---|---|---|
| Can the evaluator recognize a change? | Replayed controls, real paired result, verified grading and repeated-search operating characteristics | Fix the evaluator or design and replay the affected evidence |
| Can this exact root enter development? | Compatible evaluator version, reproducible source and binary, current route, metering, unchanged-run variation and adequate development budget | Collect only the missing checks or retain the root |
| Can a child become the next parent? | Validated patch, common development and protection checks, gain on a fresh paired block, historical floor and known cost | Record the failure and continue from the previous parent if funded |
| Does inheritance add value? | Locked recursive and equally funded fixed-base finalists compared with H0 on independent research families | Report no demonstrated advantage or inconclusive evidence |
| Is a deployment justified? | Separate production comparison, sealed confirmation, retention, cost, canary, rollback and signed human review | Retain production |

## Implementation order

### 1. Freeze the evidence and encode the contradiction

Start in `tests/test_rrsi.py`, `tests/test_calibration.py`, `paired_replay.py` and `rrsi/planning.py`. Use the evaluator's frozen ledger and plan digests referenced by the reports. Record the grader, model request, transport, cost definition, controller version, family map, draw count, seed and scope of each result. Keep the 432-slot inventory and 288 executed adapter comparisons separate. Preserve skipped conditional slots and invalid costs.

Write regression tests that reproduce the old 0.4119 result and the paired positive result on their respective inputs. Add a passing paired gain with a cost hold, a cheaper failure, both identical-copy orientations, a harmful change, missing usage, a protected loss and an incomplete block. A tied 3/3 candidate against 3/3 contributes zero to the paired difference even if the other unchanged copy scored 1/3. A task cannot be counted twice by renaming a related repair.

**Exit test.** Offline replay can demonstrate evaluator sensitivity while withholding candidate nomination. No provider, generation, validation or private task is needed.

### 2. Qualify the evaluator once per compatible protocol

Add `rrsi/qualification.py`. Reuse `paired/rule.py`, `paired/validate.py`, `rrsi/selection.py` and the audit routines. Replace the single-comparison approximation in `rrsi/planning.py` with an offline runner that exercises the actual parent decision for both lanes across all planned rounds. Keep simulated data incapable of issuing live credentials by itself.

Freeze the useful effect, acceptable false parent-advance risk, detection target, tolerated protected losses, time and token limits before evaluating alternatives. Start from the documented paired planning targets and show feasibility across plausible effects and budgets. Do not transplant the 13.2-point observed gain or the earlier noise range into a new threshold.

Resample whole families with repeats and order blocks intact. Include no change, broad and concentrated gains, harm, shared drift, correlated outcomes, cost growth, selective missingness and a sequence of small losses. Carry each accepted parent and running best forward. Exercise early stops, repeated proposals and the complete cost and retention rules. Measure the chance of any false advance over the full study, detection of a worthwhile effect, false harm, inconclusive rate and total spend. Report uncertainty on independent seeds. Count every planned look across both lanes. An exploratory common panel supplies no independent vote.

Write an evaluator-owned `qualification.json` containing the rule version, input digests, replay outcomes, simulated operating characteristics, scope and invalidation reasons. Derive the decision by recomputation. A saved boolean alone has no authority.

**Exit test.** A protocol meeting its declared targets can qualify using compatible historical evidence. An underpowered protocol reports the specific shortfall. Changing the scoring rule or sampling design invalidates the affected qualification, even if the binary is unchanged.

### 3. Verify the current root without a manual winner

Change `rrsi/snapshot.py::freeze`, `rrsi/controller.py::load` and `eval_suite/campaign.py::plan_from` together. The normal root snapshot builds H0 twice and checks source inventory, executable hash, toolchain, native duplicate-read configuration and worker image. Move the state-cue patch, `probe.bin` and the third-arm requirement to the historical or explicit diagnostic path. The current campaign loader rejects a baseline-only plan or a baseline plus milestone without a candidate. Add a dedicated validated root plan for the new mode. Keep the milestone separate from the identical control.

Add `rrsi/readiness.py` to bind the qualification to the current root. First audit existing compatible receipts. When necessary, run the smallest preplanned balanced block of independent identical H0 copies that can settle the missing question. Test a real saved edit, malformed control, missing edit, duplicate read and a no-duplicate control. Verify CLI request identity, grade replay, response IDs and costs. Estimate current variation with `selection.noise` on unchanged pairs. Require usable headroom and stable protected successes. A small smoke test cannot certify statistical precision.

Write `root-check.json` with source and binary digests, model and effort, CLI and wrapper identity, flags, worker and grader versions, workload identity, freshness checks, baseline, tolerance, spend and response IDs. If provider revision is opaque, record that explicitly and use concurrent controls to check drift. Do not reuse a historical adapter score as a native measurement.

| What changed | Evidence to refresh |
|---|---|
| Same frozen study and intact receipts | Replay without new calls |
| Source, executable, flag or CLI changed | Rebuild and check affected routing, grade and cost paths. Refresh unchanged controls where variation may have changed |
| Grader, workload distribution, model, objective or decision rule changed materially | Requalify affected evidence and operating characteristics under a new study ID |
| Accepted descendant inside the frozen edit policy | Use the parent decision and contemporaneous controls, with no new manual intervention |
| Drift, receipt mismatch or missing spend | Stop the affected study and preserve the evidence |

**Exit test.** A compatible root with sound unchanged controls can enter with zero manual candidate builds. Invalid evidence yields zero proposer calls. A change in binary identity cannot silently inherit the older root's tolerance.

### 4. Replace every entry dependency and keep release authority separate

In `rrsi/controller.py::preflight`, separate development, research and release feasibility. In the current code a release-specific bound can stop development even before the old calibration runs. Require sufficient independent families, power, protected controls, source access, storage and enforceable budgets for the declared study. An explicitly development-only study can end at the parent decision. It cannot claim transfer, touch private tasks or be relabeled as a release study later. A full research study must reserve independent validation and research work before it starts. Report release infeasibility separately and keep deployment blocked.

In `controller.py::run`, replace the recursive path's `calibration.require_ready`, `calibration.design`, manual report and response-ID dependencies with a replay of the two new records. Bind both digests to the journal before the first dispatch. Carry baseline, tolerance, prior IDs and spend forward. Audit `groups`, `finalize` and `consume` so a development-only plan neither loads nor consumes sealed data. Preserve the existing three-arm path for old studies and leave the historical `rrsi_loop.py` behavior explicit. Do not enable search by returning a constant true value.

Update `rrsi/__main__.py`, `run_eval.py` and `drive_rrsi.py`. Provide separate planning, qualification, root-check and run operations. The normal run automatically reuses verified evidence and executes funded missing checks within its authorization. Require an explicit version for legacy replay. A failed decision records actionable reasons, reserved and actual cost, and no new proposal. No silent fallback to the old manual gate.

**Exit test.** A valid development plan with an impossible release bound reaches a scripted proposal and ends with production unchanged. The same plan cannot open a private batch or authorize deployment. A missing qualification, insufficient development power or unknown charge blocks the first call.

### 5. Prove recursive behavior before enabling live search

Run a scripted full driver test in `tests/test_rrsi.py` using the real readiness, journal, pairing and selection paths. Accept A, reject B, simulate an interruption, and accept C whose edit requires A. Verify the final source and executable, rejected costs, unchanged production pointer and no double billing. The fixed-base arm receives the same proposal, feedback and evaluation budgets but starts every edit from H0. Neither arm sees the other arm's ideas. Include a zero-acceptance run.

Exercise the final selection on unopened families, a dependent-edit ablation, a costly winner, a protected tie, private reuse, drift and a replay with no provider access. Preserve the production hold on the experimental CLI route in `promotion/campaign_gate.py`. Do not change the release margin as part of this migration.

Run the focused suites, then the complete evaluator suite and the repository verification checks. Capture a versioned dry-run report showing which evidence was reused, refreshed or rejected and why. Start a bounded live pilot only after the new decision passes, an approved budget is available and the requisite fresh families are reserved. No live study is part of this planning change.

**Completion standard.** The first proposal can be reached without a manual win. Every new parent can be reproduced and independently justified. Two accepted inherited changes demonstrate accumulation. A separate gain over matched fixed-base search supports the value of inheritance. Independent replication is required for a sustained-improvement claim.

## Keeping later sessions current

Read the active PC instructions, [decisions](decisions.md) and [decision log](../evaluation_decisions.json) together. Resolve conflicts by scope and explicit supersession. Check the code and live state separately. If the design has changed but the implementation still enforces an older rule, record the gap and fix the relevant entry points. Never treat an old runbook as authority to reverse a later decision, or a plan as proof that a gate has been changed.

When the migration lands, publish its test results, update the current decision and operator commands, label the old procedure as replay-only and refresh the Mac recovery pointer. Reopen the reuse policy if instrumented controls show material drift, grading faults, unacceptable false advances or insufficient sensitivity. Identify precisely which evidence became invalid before requesting another run.
