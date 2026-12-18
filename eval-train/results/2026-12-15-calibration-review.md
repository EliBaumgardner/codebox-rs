# December 15 local calibration review

The PC working tree was based on `9951f1e` with local changes. No model was rerun for this review. Retain the existing build. The 16K results provide development evidence. Neither run establishes readiness, the variation of the model on future requests or a transferable acceptance threshold.

## Existing evidence

The evaluator account holds `runs/full-window-7DizoV8d/overnight`. Use the frozen controller for historical reproduction. Read `variance.json`, `comparison-summary.json`, `comparison/plan.json` and the independent grades. Keep the 22-task repeatability panel separate from the 14 development and two retention exercises in the later navigation comparison. Earlier [budgeted campaigns](2026-12-14-rrsi-calibration.md) used different settings.

- The first block of two identical builds on 22 tasks gave 65 complete pairs and one invalid Two Bucket control. Five pairs differed. Two more repetitions per build gave 44 pairs with three disagreements. Across the 109 complete pairs, 97 both passed, four both failed, seven favored baseline and one favored the copy. Disagreement was 8/109. It is not an acceptance threshold. Examine order and shared conditions before interpreting the asymmetry.
- Retrospective check using the first block alone to define the groups. Nineteen tasks passed all 114 earlier attempts and all 76 later attempts. Alphametics, Connect and Two Bucket had eight passes, nine failures and one invalid earlier attempt. On those three tasks the later attempts gave five passes and seven failures. All seven later failures fell in the same three tasks. This is same-task recurrence on one workload. It cannot predict the pass rate on a new repository task.
- In the 16 valid failures across those blocks, four verifier logs say “No submitted changes.” In seven, at least one failing test file and line already appeared in shell observations. Five had changes without a matching marker. To reproduce, scan the provisional and replication trial directories for failing results. Match trace observation call IDs to `run_shell` and intersect the distinct `*_test.cpp:line: FAILED:` markers with the verifier log. These observations do not establish what survived prompt fitting. Check successes too before proposing to retain diagnostics.
- The separate navigation comparison had 41/42 successes for both baseline and candidate on development. They exchanged one win and one loss. The identical copy recovered the baseline miss. The Bob control returned `limit`. The frozen plan has no episode cap and a 16,384-token window. The proxy sets this status when the fitted request leaves no generation space under this configuration. The final successful call used 15,466 input tokens. That number does not measure the rejected request. Reproduce prompt fitting at the boundary and inspect the separate Two Bucket grader interruption before any full run. Neither invalid control may be replaced.

## Feasibility replay

For each development task take the recorded baseline and control pass counts. Give the hypothetical candidate all repeats and assume clean retention. Subtract the absolute control difference from each possible gain. Group by family. Run both hypothetical values of the missing control independently. This is a diagnostic bound only. The original evidence remains incomplete.

The 22-task panel after five repeats yields zero or one positive family margin in the recorded direction. The 14-task panel yields zero in either scenario. Even reversing the two identical builds leaves at most three positive families in the first panel. Repeating the already solved tasks would not add independent families.

The proposed 84 attempts would have tested a changed harness on only four cases. Four independent wins have best possible one-sided tail 1/16, above 0.05. The real controller requires three arms on every development and retention task. Twelve development cases alone would cost 108 attempts at three repeats, before retention. Session and single-turn cases cannot share one campaign. Do not use that allocation for calibration.

## Preflight checks on the evaluator PC

Using a separate copy of the overnight controller with the new preflight code, I ran `python3 run_eval.py calibrate --plan PLAN --preflight` on prefixes of the frozen development task list with both retention cases. The 4- and 5-task prefixes failed, the 6- and 14-task prefixes passed the structural check. A required stable baseline success leaves at most three winning families for four single-task families. This is stricter than the generous four-win illustration above. The 14-task case has 13 theoretical opportunities but zero wins after considering the observed controls. This difference is why both checks matter. All of these runs were dry checks. No readiness receipt was created.

## Next decision

Use existing traces to test whether a general change affects the observed failure mechanism. Start with paired successful and failed histories on the same task. For new work, sample disjoint real requests by workflow and prior failure pattern. Qualify the fixtures before model runs. Use only new development data for missing planning quantities. Do not set a desired pass percentage, number of tasks or recovery treatment by analogy. The [research procedure](../EVALUATION_PLAYBOOK.md#decide-whether-another-run-can-change-the-decision) and [feasibility checks](../../docs/EVALUATION_METHODOLOGY.md#feasibility-before-inference) specify what to freeze, simulate and confirm.

[Google RRSI, tables 3 and 6](https://arxiv.org/html/2609.24972v3) reports coding gains of 6.0 and 14.1 points during development and 1.8 and 2.2 points on SWE-bench Verified. Use small transfer gains as stress scenarios alongside zero, meaningful local gains, concentrated effects and regressions. The paper does not supply this model's effect or sample size.
