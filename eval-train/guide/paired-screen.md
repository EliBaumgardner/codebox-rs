# Recognizing changes to CodeBox

See [the first measured intervention](paired-result.md) for the observed decision and its limits.

The [earlier Luna study](luna-cli2.md) found 25 delivery flips and 20 code-quality flips in 135 matched pairs. The absolute task penalty in the original readiness rule would assign a loss to a perfect candidate on nine families. Keep that rule available for historical and production checks. Use this [paired development screen](../paired/rule.py) for the separate decision to investigate a proposed change. It can nominate a candidate, never release it or start search.

## Unit of analysis

Compare the incumbent and revision on the same C++ requests under the same model, time allowance and grader. Randomize which runs first independently by family, then alternate for that family across rounds. Each family has one task. Give each draw one first-attempt vote. Missing edits count as unsuccessful assignments. Keep incorrect submissions separate. Costs include the first call, corrections, failures and cached input once.

For each family subtract incumbent passes from revised passes. Average the resulting differences after dividing by the draw count. Under the sharp null of no treatment effect and randomized exchangeable order, swapping the two repeat vectors in a family flips the sign of its difference. Convolve those signs exactly to test the observed aggregate difference. Zero differences cannot vote for improvement. Correlated failures across worker slots, interference or provider drift may compromise this interpretation. Report order, block and project sensitivity. The family bootstrap interval is descriptive after adaptive sampling.

Raise a development signal only when the upper-tail probability passes the current error allocation and the observed gain is at least two percentage points. The latter is a planning target. It does not prove the true effect exceeds two points. Retain each observed loss for investigation. A hard violation vetoes. Missing evidence invalidates the comparison. Increased total tokens, any reference-budget overrun or a protected decline withhold nomination. Production safety and independent confirmation still require their own evidence.

## Allocation and stopping

[The driver](../drive_paired.py) uses the standard schedule unless a precision schedule was explicitly selected before scoring. A look covers every family at the same repeat count. Never select cases for extra draws based on failures.

| Profile | Repeats per arm at each look | One-sided gain error spent |
|---|---|---|
| Standard | 3, 6 | 0.010, 0.040 |
| Precision | 6, 12, 30 | 0.005, 0.005, 0.040 |

The sum is 0.05 per direction. Divide every allocation by the number of candidate comparisons fixed in advance. This controls gain signals across those planned comparisons under the null assumptions. New hypotheses chosen after seeing results need fresh evidence. Do not use this allowance indefinitely. The harm test has its own separate directional budget.

Stop on a signal, veto, invalid evidence, nonpositive observed gain, last look or insufficient wall time. Continue an unresolved positive gain on the next complete balanced block. A futility stop is a spending decision. It cannot demonstrate equivalent performance. An incomplete block cannot issue a positive conclusion. Preserve reservations, complete costs and any earlier look separately. Time-limited runs can use less than a profile's full allocation. The large precision schedule is primarily an offline planning option under the current time budget.

## Replay and challenge

Use the previous evaluator's `inventory-analysis/inventory.json` as `previous.json`. It lists the 45 fully observed families. In the new evaluator snapshot run the following offline.

```sh
python3 -m paired.validate previous.json confirmation
python3 paired_replay.py previous.json confirmation/challenges.json
```

The [planning analysis](../paired/validate.py) replays both label orientations, then draws paired outcomes with the observed task probabilities smoothed by a half-success and half-failure. Scenarios include no change, harm, broad and targeted improvements, shared randomness, drift and three planned proposals. Rates measure detection under these assumptions, before cost and protection holds. The [controls](../paired_replay.py) include a hypothetical perfect repair, an expensive gain and missing evidence. Synthetic tests never authorize adoption.

## Delivery and measurement

The revision operates at the CLI interface to the CodeBox worker. It distinguishes an untouched workspace from a subsequent step with saved changes, supplies current paths and file contents, and requests typed operations before summary text. If the first reply requests no action, the worker gets one further chance within that assignment and budget. The CLI adapter never turns prose into an authorized edit. There is no correction after a malformed envelope or after an executed operation. A public pass alone cannot establish correctness. Both routes use the same guarded CodeBox binary.

The [controller](../paired/run.py) freezes input identities, tool versions, randomization, look schedule and maximum spend. Keep the 45-family reference as `previous.json` inside the isolated snapshot. Start from a fresh snapshot with the [reviewed panel](luna-workflow.md), pinned binary and image. Freeze the base inputs with `python3 -m luna plan panel study --binary ./codebox-rig --image "$image" --jobs 12 --seed 20261229`. A new evaluation uses a fresh study directory. On the Mac, in the matching eval-train directory, invoke `python3 drive_paired.py OPERATOR_HOST ABSOLUTE_SNAPSHOT`. Optional arguments are `--profile`, `--seed` and `--proposals`. The Mac supplies saved CLI login and metering. Only the evaluator sees verifier inputs.

The driver runs the [offline preflight](../paired_preflight.py), qualifies controls, tests both routes, schedules the matched experiment and replays the evidence. It writes a [diagnostic breakdown](../paired_diagnostics.py) and [local report](../paired_page.py) in the evaluator's study directory. The qualified controller copy is immutable. Run the audit inside its own snapshot, even when a newer checkout contains the same analysis after formatting. Only the isolated controller runs the hidden checks. Public plus hidden grading has a 30-second deadline in each clean grade. A disagreement between two clean grades is a failed invariant only with an explicit assertion counterexample. It is recorded as unstable. Otherwise withhold the result. A check process that exhausts the execution deadline cannot pass. Keep the 240-second solver limit and the 200,000-token reference, enforced between CLI calls. A started call can exceed the reference.

The [results audit](../paired_results.py) checks the frozen CLI events, distinct response IDs, submitted trees, grade logs, correction flags and look decisions. Review the first fixed look as the new baseline even when the controller requests more rounds. Later estimates are conditional on the stopping path.


## Validation record

The 45-family reference is the earlier 405-attempt subset with complete grades and costs. Replay the absolute sign penalties in [the previous study](luna-cli2.md) separately. On those same observations, the new rule signaled no gain for either orientation of the identical copies at the first look. It identified the hypothetical perfect repair, rejected a tie and a harmful scenario, and withheld nomination for a hard violation, missing usage or higher spend. The artificial controls have unit costs. They are tests of the procedure.

Development seeds 20261223 and 20261224 suggested that looks at 3, 6 and 24 draws gave only 74–76% detection for five points. We moved the longer schedule to 6, 12 and 30 before checking seeds 20261227 and 20261228. Each scenario used 2,000 experiments per seed. No live CLI runs were used to choose the thresholds.

| Schedule | False gain, unchanged | Detection at +2 points | At +5 points | At +9.2 points |
|---|---:|---:|---:|---:|
| Standard | 3.2–3.5% | 10.3–11.4% | 35.8–36.5% | about 82% |
| Precision | 3.4–4.0% | 25.3–27.0% | 87.0–87.2% | 99.6–99.7% |

Ranges show the two independent seed estimates, not confidence intervals. The requested +10 points averaged +9.17 after clipping improvements at the ceiling. The standard detection lower Monte Carlo bound exceeded 80% at that gain. The longer schedule's lower bound exceeded 80% at five points. The largest upper bound across the unchanged, correlated and three-proposal null checks was below 5%. This validates the planned development test under those scenarios, not all workloads. Neither design reliably detects a two-point improvement.
