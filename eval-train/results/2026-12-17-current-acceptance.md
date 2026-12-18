# Does a good candidate become the next parent?

December 17, 2026. **No live acceptance rate is known.** The search is held. The current code was frozen after the production Luna repair update. Replaying the three-round design against archived costs yielded no confirmed first parent changes on 20,000 simulated five-point gains for either the paired control or the stability challenger. Stability gave 915 candidates one provisional follow-up. No provider calls, private work or installation changes were made.

[Decision lookup](../guide/evaluation-context.md), [locked design](current-acceptance/acceptance-study.md), [counts, intervals and provenance](2026-12-17-current-acceptance.json), [runner](current-acceptance/measure_acceptance.py) and [independent first-step calculation](current-acceptance/check_acceptance.py).

## What counts

A good candidate in the primary scenario increases expected verified first-attempt success by five percentage points across the modeled workload without increasing expected cost or damaging protected behavior. The primary event is a change to the trusted parent on the first recursive proposal, divided by all starts. A provisional step permits one descendant. A quality signal, a shortlist place, a validation nomination, a later win and a signed release each answer different questions.

The [simulation](../rrsi/simulation.py) invokes the same [advance decision](../rrsi/selection.py) as the [controller](../rrsi/controller.py). The evaluator audited the historical control and adapter records, including supplemental grading. It resampled three-attempt records from 45 complete C++ families, preserving the observed charges when a failure converted to a success. The production [recheck profile](../guide/luna-production.md#production-repair-default) has no contemporary unchanged-copy panel of that size. These are estimates for current selection code on older observations. They cannot predict the actual production rate.

## Results

Two disjoint seed ranges gave 10,000 starts apiece. The design used 11 common families, one stable protected family, 12 fresh families, three attempts, four lanes, three rounds, a planning tolerance of 3/33 and three targets per ordinary panel. The targets in this comparison are fixed positions. The broad effect is independent of those positions. The trial allowance is 0.05 over twelve decisions. Every row has 20,000 starts. Columns report counts, not percentages.

| Assumption | Paired confirmed | Stability confirmed | Stability provisional |
|---|---:|---:|---:|
| Two-point gain | 0 | 0 | 640 |
| Five-point gain | 0 | 0 | 915 |
| Five points with alternate outcome draws | 3 | 2 | 820 |
| Five points with prices forced equal | 42 | 26 | 2,780 |
| Ten-point gain | 6 | 4 | 1,870 |
| Unchanged | 0 | 0 | 401 |
| Ten-point harm | 0 | 0 | 35 |
| Five points with protected failure | 0 | 0 | 0 |

For zero out of 20,000, the upper endpoint of the two-sided 95% Wilson interval is 0.0192%. For the provisional 4.575%, the interval is 4.294% to 4.873%. These [Wilson intervals](https://www.itl.nist.gov/div898/handbook/prc/section2/prc241.htm) describe Monte Carlo error under this design only. The two seed ranges reuse the same evidence. They cannot quantify new-work or provider uncertainty.

## Where the five-point gain was lost

The fresh quality signal alone occurred 40 and 31 times. The common quality checks also passed in 20 and 22 of those cases. Of those 42, nine cleared the common price rule and three cleared the fresh price rule. None cleared both. The [separate calculation](current-acceptance/check_acceptance.py) reconstructed the first panels and checked exact paired tails. It reproduced the common, isolated, equal-price and accepted counts for each seed. This isolates a strict spending effect on these draws. Even equal prices leave 42/20,000, or 0.21%, confirmed on the paired path. Pricing alone cannot solve the small-panel limitation.

The simulator reported at least one useful acceptance anywhere across three rounds and both modes in 7/20,000 paired and 2/20,000 stability searches. This diagnostic is separate from first parent acceptance and from verified transfer. The broader study uses idealized stable anchors, synthetic improvements and fixed historical charges. It does not measure proposal quality or represent all operational interruptions.

## What earlier results still mean

- The [longer paired schedule](../guide/paired-screen.md#validation-record) detected a five-point signal in 87.0% and 87.2% of single comparisons before cost and protection. It allowed 30 attempts per version per family.
- [Repeated validation](2026-12-17-luna-validation.md#independent-seed-replication) nominated useful changes in 36.97% and 29.34% of searches, up from 1.37% and 0.30% on matched controls.
- [Progressive screening](2026-12-17-slate.md) selected the single useful proposal among eight in 47.32% and 37.90% of starts. Confirmation was outside that screen.
- [Scoped development](2026-12-17-stability.md) extended 18.17% and 17.71% in a parent-only, targeted rescue replay with different panels and effect sizes. It did not measure permanent admission.
- The initial [live candidate](2026-12-17-round-one.md) was a diagnostic with no authority to advance. Its underlying quality was unknown.

The new run leaves all of those observations intact. Reopen live selection only with a verified current root, affordable independent families, a realistic joint price and protection model, and replicated whole-search evidence.

## Reproduction

The evaluator directory is /home/evaluator/runs/current-acceptance.2OQxHdNn. From its frozen controller use a fresh destination for both commands. The design and result bind the actual selector and scoring versions. The [installed control](../guide/luna-production.md) is a separate process.

```sh
python3 -B measure_acceptance.py ../../stability.SgYI7NfS/candidate.json ../fresh
python3 -B check_acceptance.py ../fresh ../../stability.SgYI7NfS/candidate.json
cmp ../fresh/summary.json ../run/summary.json
```
