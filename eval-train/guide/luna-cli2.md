# Luna Low on 48 C++ repairs

December 16, 2026. The workload exposed recurring wrong code and repeatable strengths. Keep the incumbent. The production gain test could not qualify even a hypothetical perfect candidate with these recorded unchanged controls.

## Full assignment inventory

All 432 assigned sessions ran. Each family received six independent CodeBox sessions and three plain CLI sessions. A verified pass requires the saved edit to meet the independent checks. The solver had 240 seconds. The CLI requested GPT-6 Luna at low effort. Its backend revision was not independently observable.

| Workflow | Verified | Wrong | No edit | Solver timeout | Grader timeout | Success | Submitted accuracy |
|---|---:|---:|---:|---:|---:|---:|---:|
| CodeBox A and A2 | 206 | 46 | 34 | 1 | 1 | 71.5% | 206/252 |
| Plain Codex CLI | 118 | 15 | 10 | 0 | 1 | 81.9% | 118/133 |

The gap was 10.4 percentage points in favor of plain CLI. CodeBox used at least 13,620,502 reported tokens, compared with 12,958,699 for plain CLI across half as many attempts. One interrupted CodeBox call had unknown final usage. One plain CLI session exceeded the 200,000-token reference. Cached input counts once. These quantities do not establish price. Throughout this report B means plain CLI, including in JSON fields using the earlier name `direct`.

Both workflows delivered plausible code that passed the public example and failed stronger checks. CodeBox had 41 such failures and plain CLI had 14. All 34 CodeBox misses had write tools available in the recorded catalog. Separate handoff quality from the grade. An answer can state that a task is blocked without delivering code. A correct file can also have unresolved style findings.

## Repeatability on the matched subset

Exclude all nine draws for each of three families affected by a dispute or deadline. This leaves 45 families and 405 trials. These are conditional development estimates. Excluding disproportionately difficult work can bias them. Do not treat unrelated repairs within one codebase as independent evidence of repository transfer.

- CodeBox passed 197/270 (73.0%) and plain CLI passed 114/135 (84.4%). The paired, within-area family bootstrap interval for CodeBox minus plain CLI was -19.3 to -3.7 points, centered on a measured gap of -11.5 points. Omitting any one of the three projects left the gap negative.
- The two unchanged CodeBox copies exchanged 25 wins and 20 losses on 135 matched pairs. Their aggregate difference was only 3.7 points. Under exchangeable label swaps the central 95% range for the difference between two three-repeat scores was -9.6 to +9.6 points. Including all assignments as verified success or no verified success gave 50 disagreements out of 144 and a range of -9.7 to +9.7 points. This is a fixed-panel estimate, not a universal cutoff for a future model.
- Across all within-task pairs, outcomes disagreed 30.1% of the time with CodeBox and 19.3% with plain CLI. These pairs overlap. At equal repeat count, the estimated share passing all three was 47.4% versus 66.7%. CodeBox used 64,022 tokens per verified pass versus 105,711 on the fully recorded families.
- Thirteen families passed all six CodeBox attempts. Nine had repeated wrong submissions. The other errors merit investigation, even when they did not recur.

## Which variation to address first

On the 45 complete families, pair A and A2 by task and block. Of 45 differences in verified success, 25 paired a pass with a missing edit and 20 paired a pass with wrong code. Compare three-draw counts per task. A2 scored below A on 14 tasks despite identical builds. These counts measure outcomes. They do not prove delivery fixes would recover every miss.

The recorded console_calls task illustrates the penalty. A scored 3/3 and A2 scored 1/3. Even a candidate scoring 3/3 earns a margin of minus two because the rule subtracts the absolute copy difference. See [comparison.py](../eval_suite/comparison.py#L104) and [calibration.py](../eval_suite/calibration.py#L158). Use unchanged differences to estimate uncertainty in the aggregate paired gain. [RRSI](https://arxiv.org/html/2609.24972v3) calibrates the spread of unchanged evaluations. [Paired inference](https://arxiv.org/html/2411.00640v1#S4.SS2) retains the task match.

Prioritize diagnosis of non-delivery and compare an alternative development rule offline. Preserve missing edits as unsuccessful assignments. Keep hard violations and cost controls, investigate individual declines, and require separate evidence of protected performance and fresh confirmation. Reconsider after measuring the full alternative rule on no change, gains and harm, including repeated proposals.

## What the tests distinguished

`frame_clock` copied the callback before dispatch and lost its mutable state. `call_redirect` replaced the symbol even when a caller took the function address. `bank_scan` mishandled a partial two-byte prefix. `voice_match` compressed a 128-bit cost into 64 bits. These are examples from the archived submissions. `figure_chain` failed on all nine attempts, eight at the same toggle assertion. Clarify the distinction between deselection and deletion in a future version and preserve the original wording and grades here.

The twelve replacement tasks yielded 46/72 CodeBox passes and 27/36 plain CLI passes. The 36 earlier unexposed tasks yielded 160/216 and 91/108. The mix, family dependence and small sample limit that comparison. High-value future work should retain explicit contracts, state across calls, cross-module consequences, adversarial schedules and an independently checked alternative.

## Sensitivity and search

The paired planning test detected a modeled 9.2-point increase in 1,179 and 1,112 of 2,000 studies using two seeds. The smallest broad increase in the tested grid that met the 80% detection and 5% false-alarm planning bounds for both seeds was 12.7 points after clipping. At that increase the paired test signaled 1,721 and 1,717 times, versus one and zero for the production screen. Simulations used equal cost, conditional independence and an ideal retention anchor. They cannot qualify a change.

Doubling to six draws per configuration detected the modeled 9.2-point gain in 85.8% of 2,000 simulated comparisons under one seed. The full screen still accepted zero. Test alternative development rules offline before spending more on repeats. In the actual sign calculation even perfect performance could produce at most eleven winning families and nine unavoidable losses. The best sign tail was 0.412 against the 0.05 requirement, before the cost and retention checks.

## Intervention and final decision

A separate development diagnostic compared a [review instruction](../results/luna-review.patch) with a contemporaneous incumbent and an identical copy. The instruction asks the solver to check requirement interactions and one uncovered edge case. The controller checked actual prompt exposure. A single pass per setup was chosen because the baseline showed insufficient sensitivity for qualification. These observations cannot establish a general regression or authorize a new build.

| Setup | Development successes | Wrong edits | Missing edits | Development tokens | Retention successes |
|---|---:|---:|---:|---:|---:|
| Incumbent | 8/12 | 2 | 2 | 842,966 | 1/2 |
| Identical copy | 8/12 | 3 | 1 | 823,692 | 2/2 |
| Review instruction | 4/12 | 5 | 3 | 960,959 | 2/2 |

The candidate used 202,112 tokens on one task. The overrun disqualified the original comparison after 41 assignments. [One remaining incumbent observation](../luna_diagnostic.py) ran separately on the untouched slot. The table uses all 42 for description. The original rejection, logs and overrun remain unchanged. The diagnostic patch was never installed in the production build.

The [decision](../luna_decision.py) retained the incumbent. No RRSI optimization began. The screen lacked sensitivity, full evidence had exceptions, the change exceeded budget and the diagnostic had neither the three required repeats nor independent validation families. Before reconsidering search, test a rule offline that preserves hard failures, measures aggregate benefit on paired tasks, and checks protected quality losses with explicit margins. Require an independent calibration and confirmation. Do not add a margin solely to pass this comparison.

## Protocol changes and audit trail

The evaluator directory is `~/runs/luna-cli2.9feElPeC`. The plan fingerprint is `5963cd63242044eeaa5284a31e1e3a814cf0a80fb18ee26446989b9fdb96b351`. The panel digest begins `7550d578456d`. The same binary, image, recipes and assignment order were retained across all stages. This is an amended development study, not a preregistered confirmation. No earlier model assignment was replaced or retried.

- `study` stopped after 36 complete observations. Multiplying the slowest triple by the number of waves projected 3,357 seconds. [The extension](../continue_luna.py) estimated total work per worker plus a tail per block, projecting 2,400 seconds. The cumulative scored time was 1,805 seconds, within the original 2,700 seconds, excluding pauses for review. The extension kept valid missing edits as outcomes. It stopped on unusable evidence.
- `extension` reached 123 assignments. The original `state_copy.0.B` record remains invalid there. The writer failed to lock the published value. The submitted code violated the required invariant on 20/80 isolated repeats and the reference and alternative passed 80/80. [The adjudication](../finish_luna.py) counts this as a wrong edit for the development inventory only. See `concurrency-audit`.
- `measured` reached 391 assignments. One CodeBox solve timed out on `rate_bridge`. The plain CLI submission for `scratch_lease` hung during verification and again in 7/10 runs. Both controls passed 10/10. See `scratch-replay`. [The inventory](../complete_luna_slots.py) ran only the 41 untouched slots. A CodeBox submission also hung on that task. Requesting two cells with only one free reproduced the stall while both controls returned. See `no-fit-replay`. Keep both grader timeouts distinct from incorrect graded submissions.
- `inventory/ledger.json` preserves the 432 records. `inventory-analysis/inventory.json` separates the complete-family analysis from the operational inventory. [The analysis](../luna_inventory.py) verifies receipts, grade logs and CLI usage. See [the operating guide](luna-workflow.md) for the subsequent intervention and gate.
