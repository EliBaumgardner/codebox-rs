# What CodeBox already detects

December 19, 2026. Decision `restore-paired-evidence-20261219`. This audit uses existing results only.

**Keep the paired precision result as the development reference. Retire the all-area design from planning.** The open question is whether an improvement can survive independent checks for hidden losses at an affordable cost. A claim that each area gets better would require different evidence from a claim that overall delivery improves while other areas remain protected.

## Original evidence

The [saved evaluator preflight](2026-12-19-precision/checks-precision.json) comes from `luna-paired.bNyMYdB6/preflight/checks-precision.json` on the evaluator. Its SHA-256 is `58d22d42072ee3cad82f41868e8ba425db22a93f6549e279ab0d6a4ae8cdd151`. Both source digests matched the corresponding confirmation files. The preflight and confirmation copies are the same evidence.

| Question | Verified result | Scope |
|---|---|---|
| Can a paired comparison detect a five-point gain? | 1,740/2,000 and 1,744/2,000. The lower endpoints of the two 95% simulation intervals were 85.45% and 85.66%. | [Precision schedule](../guide/paired-screen.md#validation-record), 45 fixed families. Up to 30 draws per version per family before cost and regression checks. |
| How often did identical versions signal a gain? | 79/2,000 and 68/2,000. The largest upper endpoint across the recorded null checks was 4.90%. | A false signal under no change is different from accepting a change with a real loss in one area. |
| Can the independent evaluator accept a prespecified gain? | 2,716/3,000 with triples and 2,389/3,000 with individual draws. The scripted controller check accepted 1,734/2,000. | [Independent comparison](2026-12-17-winner.md) with price per verified repair. The installed December 19 replay reproduced the first two counts on the same seeds. |
| Does it catch a five-point loss in one area offset by gains elsewhere? | 258/1,500 and 329/1,500 harmful candidates passed at the ordinary ceiling. At four times the ceiling, 14/1,500 and 26/1,500 passed. | [Archived validation rows](2026-12-17-winner.json), uniform weighting, efficiency pricing, scenario `cascade`. The scenario named `hidden` uses a ten-point loss. The larger allocation was expensive and covered one decision. |

The [original simulator](../paired/validate.py) estimates a success probability for each family from the six unchanged attempts, then draws both versions on that same family. The [paired test](../paired/rule.py) keeps repeat outcomes together within each family. The looks at 6, 12 and 30 repeats use directional allowances of 0.005, 0.005 and 0.040. The number of distinct families stays 45. The maximum is 2,700 assignments across both arms. Mean repeats in the two five-point simulations were 21.729 and 21.951 per arm. The [preflight](../paired_preflight.py) checks the lower sensitivity bound and the upper false-signal bounds. Precision is an explicit profile. The standard profile has a shorter schedule.

[Research on paired evaluation and resampling](https://arxiv.org/html/2411.00640v1#S3.SS1) explains why repeated outcomes can reduce uncertainty on fixed questions. They cannot establish transfer to new repositories. The [independent comparison](../rrsi/winner.py) instead uses a frozen candidate, protected checks, a primary panel and a separate weakest-area recheck. Its source matched the installed scoring module. The installed replay reproduced 101/3,000 and 97/3,000 unchanged acceptances as well as the two broad-gain counts. The hidden-loss and fourfold results above are historical, outside that installed replay.

## Why the previous comparison was wrong

The 2.34% figure was 12/512 first nominations in a [different synthetic three-round search](2026-12-19-objectives.md). It used one pair per family. The 20.10% bound assumed 48 independent, identically distributed pairs with one outcome apiece and a particular model of disagreement. Neither applies to the repeated precision schedule.

The [all-area study](2026-12-19-acceptance.md) then changed the hypothesis, sampling model, allocation of error and amount of evidence. It required statistically significant improvement in every area. That would block a narrowly useful change even when unrelated areas remained unchanged. The [requested methodology](../../reports/Evaluating%20CodeBox%20harness%20improvements.md) separates primary benefit and protection. [Multi-metric evaluation practice](https://confidence.spotify.com/blog/risk-aware-decisions) also separates a gain from evidence against unacceptable deterioration. No new margin is approved here.

The [equal confirmation size audit](2026-12-19-acceptance/cost.json) is decisive. At 4,096 confirmation families per area, the previous fixed screen detected 10,000/10,000 gains and the all-area rule detected 9,903/10,000. Both blocked the five-point hidden-loss case there. The latter did block 152 additional smaller hidden declines. It did not establish a sensitivity improvement. The comparison had different screening costs. Preserve the raw results for audit and drop the 25,440-family allocation as a requirement or operating target.

## What still needs evidence

Keep the [December 19 reach savings](2026-12-19-reach-cost.md), exact replay and independently witnessed contract checks within their tested scope. The clean-pass reach simulation modeled a 6.22-point useful rule, not the five-point precision case. Neither result demonstrates a live model's rate of producing good proposals. The [last Luna generation](2026-12-19-rrsi-luna.md) remains closed.

A proposed replacement must identify the actual incumbent, use the same decision stage, matched candidate opportunities, family mix, repeats and total cost, and show what changed. Measure area regressions separately from unchanged controls. Report the price of a decision including failures. Reopen inheritance only with independent evidence on the applicable route and full search, with the original sensitivity and safety standards. No new simulation, dispatch or deployment accompanied this correction.
