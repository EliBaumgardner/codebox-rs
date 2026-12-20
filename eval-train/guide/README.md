# Evaluation guide index

Every document in this folder, by the question it answers. Where the project stands is in [state](../../project/state.md), not here; the full navigation is [project/README.md](../../project/README.md). Add a line here for each new guide document.

**[Objective evaluator in shadow](objectives.md).** Reproduce the saved comparison, inspect route limits and run offline development checks.

**Original evaluation plan.** [Test what each CodeBox change promises](../../reports/Evaluating%20CodeBox%20harness%20improvements.md). Seven objectives, independent checks, case selection, validation and rollout. The current rules remain in force.

- [Paired detection and regression risk](../results/2026-12-19-precision.md) distinguishes the established signal from the [retired all-area design](acceptance.md).

## Current rules

- [Current decisions](decisions.md): the evaluation rules in force, newest first.
- [Recovering the current evaluator](evaluation-context.md): what `scripts/evaluation-context.py --check` reports and how to read it.

## What to measure

- [What the owner wants CodeBox to handle](engineering-work.md) and [C++ and toolchain judgment](cpp.md).
- [How to choose fresh C++ work](luna-work.md) and [choosing problems for a harness change](sampling.md).
- [What made the prior experiment informative](transfer.md), [what the first local test must expose](fresh-repairs.md).
- Saturation of the exercise sets: [why more repeats would not resolve it](ceiling.md), [did the three-way comparison avoid it](comparison.md).

## Baselines and noise

- Local coder: [first measurement on the unchanged PC](local-baseline.md), [unchanged CodeBox on fresh repairs](component-results.md).
- Luna Low: [baseline plan](luna-baseline.md), [implementation plan](luna-implementation.md), [48-family panel](luna-panel.md), [running it](luna-execution.md), [operating a campaign](luna-workflow.md).
- Luna Low results: [first CLI study](luna-cli-results.md), [432-assignment inventory](luna-cli2.md), [what the baseline can establish](luna-variation.md).

## Detecting a change

- [Paired development decisions](paired-screen.md) and the [first measured gain](paired-result.md).
- [Positive controls](positive-controls.md): what a known gain can pass.
- [Evidence for a completed repair](completion.md): verified delivery.
- [What the simulator measures](simulator.md).

## Recursive improvement (RRSI)

- Design: [entry plan](rrsi-entry-plan.md), [run and selector plan](rrsi-run-plan.md), [controller operation](rrsi.md), [multi-generation plan](rrsi-multigen-plan.md).
- First live round: [getting to one round](rrsi-first-round.md), [the generated edit](round-one.md), [replaying it](round-one-operator.md).
- Offline studies: [provisional branches](luna-branches.md), [validation and regression](rrsi-validation.md), [candidate discovery](rrsi-discovery.md), [fixed slates](slate.md) and [their budgets](slate-budget.md), [scoped decisions](stability.md) and [operator](stability-operator.md), [candidate acceptance](winner-study.md), [multi-generation runs](multigen.md), [staged evaluation](effort.md).

## Harness changes under study

- Production Luna route: [testing the installed release](luna-production.md).
- Cost: [token optimization plan](token-optimization.md), [budget stops](checkpoint.md), [initial constraint notice](gate-notice.md).
- Repair quality: [guarded rebuild](guarded-rebuild.md), [operator](rebuild-operator.md) and [six new components](rebuild-components.md); [acting on an observed failure](review-recovery.md), [its audit](recovery-audit.md), [a public failure after correction](public-witness.md), [retaining two public behaviors](behavior-memory.md), [retaining earlier behavior](repair-retention.md).
- Local coder: [stopped multi-generation loop](local-gen.md).

## Release

- [Promoting a change on the PC](promotion.md); history in [results/README.md](../results/README.md).

## Running a campaign

1. **Define the workload** from [real C++ work](luna-work.md) with [sampling](sampling.md). The exercise sets are for regression checks only.
2. **Measure the unchanged harness** on it, including an identical copy, before testing a change ([Luna baseline](luna-baseline.md), [execution](luna-execution.md)).
3. **Check the design offline.** The [simulator](simulator.md) tests whether the sample can detect the effect; it cannot issue a readiness decision.
4. **Compare** with the [paired rule](paired-screen.md) and verified delivery. [calibration.calibrate](../eval_suite/calibration.py) runs the older three-arm comparison.
5. **Search and confirm** only under the current entry decision; [campaign.py](../eval_suite/campaign.py) separates development, validation and private confirmation. Adoption is a separate decision.

Commands are in the [playbook](../EVALUATION_PLAYBOOK.md); decision rules in the [methodology](../../docs/EVALUATION_METHODOLOGY.md#calibration-before-search). After a test, write a [result record](../results/RECORD_SCHEMA.md).
