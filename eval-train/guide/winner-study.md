# Measuring candidate acceptance

Development protocol, December 17, 2026. Before scoring. The owner requested at least 60 percent for good changes. The [latest study](../results/2026-12-17-current-acceptance.md) asked about one preselected five-point gain. That is the primary question. The [eight-proposal study](../results/2026-12-17-slate.md) additionally tests finding it. One in eight was a stress assumption. No evidence establishes the fraction of proposals that really help. [RRSI Appendix E](https://arxiv.org/html/2609.24972v3#A5.SS1) uses two proposals per round. Its development and transfer scores cannot set a conditional acceptance target.

## Comparisons and decision

Freeze every candidate before assessment. A single proposal goes directly to independent comparison. When alternatives compete, select one with paired elimination, then test only that winner. Never retest a runner-up or use the weakest-area follow-up to improve the primary score. Keep the hard token ceiling and original two-point planning floor. Require one directional 5 percent paired family test, positive overall gain, a stable aggregate floor, no excess tokens per verified repair on the primary panel, no strong area-level harm at 0.05/6, no repeated decline in the weakest area and no protected failure. All starts count. Price parity, not efficiency, is the control. Keep separate development and production authority.

[Paired analysis](https://arxiv.org/html/2411.00640v1#S4.SS2) removes shared difficulty only where results co-vary. [Sequential halving](https://proceedings.mlr.press/v28/karnin13.html) concentrates a finite budget on survivors. [Top-two sampling](https://djrusso.github.io/docs/best_arm_identification_body.pdf) also concentrates evidence but would require a credible prior here. [Selection and inference](https://scholar.harvard.edu/files/iandrews/files/inference_on_winners.pdf) motivate withholding final outcomes. Selection can still lose the only useful proposal. [Simulation planning](https://doi.org/10.1002/sim.8086) motivates explicitly fixing the estimand, design and performance measures. [Agent benchmarks](https://sage.cs.princeton.edu/trends/) distinguish run and task uncertainty.

## Sampling and stopping

Use the verified 45-family control inventory. Draw intact triples and individual attempts independently by synthetic family with common task identities, area-balanced blocks and area-matched donor prices for conversions. Test a five-point expected improvement across all areas. Also test two points, ten points, a gain restricted to two areas, wrong scope, harmful, unchanged, protected failure, intermittent and clustered damage, and alternatives with hidden harm. These simulations do not create new real families. Preserve a stress with all recorded adapter overruns. The active production repair profile has no equivalent control sample.

First reproduce progressive screening with 18, 18 and 24 ordinary families plus one anchor per stage. Use 180 families for primary confirmation, 52 for weakest-area recheck and 60 protected opportunities per arm. First ceiling 2,592 solver assignments plus root controls, valued using the higher observed mean across unchanged arms with 200,000 per attempt. For one and two proposals also allocate unused slots to independent confirmation at the same ceiling. If picking or confirming the good candidate remains limiting, increase evidence in that phase and report the new price separately. No unreported relaxation of alpha, effect size, price model or protection. Keep raw rates for the initial and subsequent budgets.

Development seeds are separate from validation. Freeze the final choice before running two new validation ranges. Use at least 3,000 validation starts per generator on the main comparison. Require the two-sided 95 percent Wilson lower limit above 60 percent on each generator before claiming the simulated objective. Show per-generator false and unsafe choices, failures and spend. Separately assess a 5 percent upper risk bound for each stress. The original 80 percent whole-search sensitivity objective remains in force for live search. No experimental result here can authorize live search, private evaluation or installation.

## Changes after the pilots

The uniformly weighted check lost about half of the localized gains. With four unchanged areas, the worst observed change can have another negative sign by chance. For the two predeclared targets the half-weight design gives both together half of the primary weight. It tolerates an outside-target decline of up to two percentage points on recheck, the original planning effect. The aggregate must still improve. Compare hidden regressions at the same ceiling and at four times the budget. Keep the uniform comparison unchanged. No post hoc choice of targets or fallback to the other method.

Primary validation uses 258 balanced families, 78 in the weakest-area recheck and 210 protected attempts per arm. The comparison changes only the price rule on identical draws. Validation and alternatives are replayed under the integrated controller with a small-panel sensitivity and an extra large-panel replication. The repeated starts are the same evidence. The separate controller check fixes the early screen to an inconclusive result and uses new seeds.

## Operator instructions

Run from the isolated evaluator source with the original exposed protocol and inventory, an unused destination and a schedule extracted from the recorded frozen plan.

```
python3 -B run_eval.py rrsi winner-study PROTOCOL INVENTORY SCHEDULE OUT --jobs 8
```

The study saves the plan before reading outcomes. The result contains counts, seed ranges, version fingerprints and Monte Carlo intervals. The grading adapter can be checked from the same directory by placing [check_controller.py](../results/winner-study/check_controller.py) alongside the entry point and running it with PROTOCOL INVENTORY OUT/frozen.json NEW_DIRECTORY. This check uses scripted early decisions and synthetic receipts. It checks exact token totals, trial counts, winner decisions and parent isolation. It cannot verify a live repair.

For a future eligible V2 development study, add the optional `finalist` manifest path and a separate `budgets.winner` reservation for trials, tokens, seconds and calls. Provide `lane`, ascending zero-based `rounds`, `design` and `panels` in that manifest. Freeze the candidate slots before seeing the scores. Use exactly one lane, one round for direct assessment, or enough screen stages to halve a larger pool to one. The design uses the fields in the recorded schedule. The primary panel needs equal numbers of validation families from api, audio, build, concurrency, plugin and ui. Each numbered screen starting with screen0 also needs a retention family. The protected panel contains retention families with three repeats each. Each of the six area names identifies a separate validation panel for the possible recheck. Use ordinary campaign task specifications. Reserve and retire all possible panels, including unused alternatives. No family, starter or task may overlap another panel.

Only an independently tested development winner is recorded. Invalid builds, missing slots, observed protected failure, hard violations or signals of harm cannot earn another comparison. A noisy early parent vote has no power to select which frozen proposal is tested. The controller locks one executable before observing confirmation. No runner-up can replace it. The additional reservation is separate from root, lane, proposal and build costs. Preflight prices each scheduled native attempt at its full token cap. The historical simulator charges sampled spend up to a total ceiling. A simulated budget is not an authorization or a sufficient native reservation.

Keep the independent parent test, private work and release gates separate. Read the [validation record](../results/2026-12-17-winner.md) before considering any use.

See [the installed operator](production-evaluator.md) for remote comparison and verification.
