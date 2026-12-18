# What the Luna baseline can establish

The [432 proposed assignments](luna-baseline.md) contain 48 planned families and no changed harness. Confirm distinct causes and report shared repository dependencies. The main score averages verified first-attempt success within each family, then equally across families. Keep passed, incorrect, missing, invalid, interrupted and unrun counts visible. Report submitted accuracy, handoff, time, all provider tokens and tokens per pass. Missing edits earn no pass. Invalid evidence leaves the comparison inconclusive.

## Measuring unchanged performance

Publish the three block scores, paired A versus A2 wins and losses, and the aggregate difference. Show all six CodeBox and three direct outcomes per task. For k draws with s successes, the fraction of unordered pairs disagreeing is `2s(k-s)/(k(k-1))`. Average by family separately for each workflow. The pairs overlap. Never count them as independent. Compare all-pass reliability at the same k, using three draws for both.

For the fixed panel, estimate a central 95% range for differences between unchanged three-repeat scores by swapping A and A2 within randomized task and time pairs under exchangeability. Report it as conditional on these outcomes. Check time trends, whole-family swaps and sensitivity to dropping each project. Three time blocks cannot establish long-term drift. For broader inference, resample paired families within the fixed workload categories, keeping repeats together. Shared project effects limit extrapolation.

After block one, stop if no task passes both unchanged runs, no incorrect edit reaches grading or a recurring execution defect prevents delivery. Keep stopped results descriptive. After completion report all-six successes, recurring specific wrong edits across independent families, delivery-only losses and [best possible headroom](../eval_suite/calibration.py). A split between easy successes and impossible failures may leave no useful opportunity. Compare any revised recipe on fresh families.

## Research review, December 16

[RRSI v3, section 3.3 and appendices](https://arxiv.org/html/2609.24972v3) calibrated three passes out of 178 coding trials for its search. The [implementation](https://github.com/google-research/rrsi/blob/main/rrsi/calibrate.py) estimates spread from unchanged evaluations or resampling within tasks. The running-best floor is a search heuristic. It provides no guaranteed false-promotion rate. Table 3 reports coding gains of 6.0 and 14.1 points in development and 1.8 and 2.2 on transfer. These are scenarios to consider, not Luna forecasts.

The [archived PC simulation](../results/2026-12-15-design-study.md) used 48 development families, three repeats, an incumbent, a copy, a candidate and one retention task. Of 2,000 hypothetical studies each, the paired test signaled 82 under no change, 923 for 50% to 60% and 1,908 for 50% to 70%. The full screen accepted zero in each scenario. The simulation used local accuracy and synthetic token costs. File hashes match its archived sources. Current `comparison.py:104-105,146-149` still records every observed drop and disallows losses. The decision logic in `calibration.py:112-167` still subtracts absolute task-level copy differences and vetoes losses.

For independent binomial counts with three trials at 50% and 60%, summing the probability of fewer candidate passes gives 25.4% per task. Across 48 independent tasks the chance of avoiding every loss is `0.746^48`, below one in a million. This explains the veto in that scenario. Real tasks can have very different probabilities.

## Before evaluating a change

Use the [paired power calculation](https://arxiv.org/html/2411.00640v1#S5) with baseline repeat variation and a range of plausible between-family effects. Repeats reduce the former. Only a real intervention can establish the latter. [Agent replication research](https://arxiv.org/html/2602.07150v3) supports sizing from measured variability. [Matched-budget comparisons](https://arxiv.org/abs/2607.12227) motivate accounting for feedback and actual cost.

Replay no change, harm and gains of 2, 5, 10, 15 and 20 points through the complete procedure. Include targeted effects, stops, drift, invalid evidence, retention, cost and repeated proposals. Distinguish 80% power to detect ten points against zero at a one-sided 5% level from [evidence exceeding a worthwhile minimum](https://lakens.github.io/statistical_inferences/09-equivalencetest.html). For the latter, power the study at a larger true gain. Report inconclusive outcomes.

Compare the current rule offline with a paired development screen that investigates noisy losses and preserves hard violations as vetoes. Separately require evidence against unacceptable protected losses, no extra token spend and fresh confirmation of one locked finalist. [Selection bias](https://www.jmlr.org/papers/v11/cawley10a.html) grows when repeatedly optimizing a noisy estimate. Preserve the existing production rule until an alternative passes independent calibration. No search is authorized.
