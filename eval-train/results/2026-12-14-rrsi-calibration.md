# Getting Codebox through its first calibration

December 14, 2026. PC working tree based on `9951f1e` with uncommitted changes. This is a record of measured results and proposed next steps. The [evaluation methodology](../../docs/EVALUATION_METHODOLOGY.md#calibration-before-search) still governs readiness.

**Decision.** Improve the system before the next full calibration. The goal is a real improvement that passes independent grading and produces a reproducible `"ready": true` result. All four recorded PC runs remain unqualified. A pilot or a synthetic replay cannot count as the first pass.

## What happened in the four runs

The baseline is the incumbent harness. The control is an identical copy that measures how much scores move with no code change. The probe is the proposed manual change. Each ran three times per task with a 1,024-token reply ceiling and a 128,000-token task budget. The counts below include every recorded row. Invalid trials make a run unusable for the decision. The runs used different code or workloads, so do not pool them.

| PC run under `/home/evaluator/` | Baseline | Control | Probe | Invalid | Readiness |
|---|---:|---:|---:|---:|---|
| `panel01/matched` | 12/33 | 13/33 | 23/33 | 7 | Incomplete evidence |
| `panel02/matched` | 12/33 | 17/33 | 25/33 | 0 | Increased token use and insufficient independent gains |
| `runs/recovery-paired-NETIDZ/isolated` | 29/45 | 36/45 | 35/45 | 1 | Invalid intervals trial, overlap loss, higher spend and weak signal |
| `runs/recovery-final-kAvjAO/isolated` | 32/45 | 33/45 | 36/45 | 3 | Incomplete evidence on hex-value trials |

All four `readiness.json` files say `"ready": false`. There were 468 trial records. A baseline, a passed grader test, a completed campaign and permission to start search are separate outcomes. The last requires all the checks in [calibration.py](../eval_suite/calibration.py#L229), including a replay of the frozen evidence. No new inference or private confirmation was run for this report.

## Why even a perfect candidate failed

In `panel02/matched`, the probe solved 13 more attempts than the baseline with no measured task losses. It used 1,046,954 tokens versus 880,527, an increase of 18.9%. Removing that cost objection alone cannot solve the problem.

[The assessor](../eval_suite/calibration.py#L113) subtracts the absolute difference between control and baseline from the probe's gain over baseline. It sums these margins within each development family. It ignores zero margins and applies a one-sided sign test to the remaining families. Retention cases protect previously solved work and contribute no development wins.

Here each family contains one task with three attempts. The largest possible margin in passes is `3 − baseline passes − abs(control passes − baseline passes)`. Divide by three for the assessor's units.

| Development family | Baseline | Control | Probe | Maximum margin in passes |
|---|---:|---:|---:|---:|
| sign | 3 | 3 | 3 | 0 |
| tickets | 3 | 3 | 3 | 0 |
| peak | 1 | 0 | 3 | 1 |
| midpoint | 0 | 0 | 0 | 3 |
| lower_bound | 0 | 2 | 3 | 1 |
| parse_int | 0 | 0 | 0 | 3 |
| ceiling | 0 | 3 | 3 | 0 |
| layers | 2 | 3 | 3 | 0 |

Only peak and lower_bound produced positive margins. The identical control solved ceiling three times after the baseline solved it zero times. Even a perfect probe could only match that swing. Midpoint and parse_int could have added two wins. With four wins and no negative margins, the tail is 1/16, or 0.0625. The required level is 0.05. A new run can yield different control results. This bound applies to the recorded pair.

The first recovery panel illustrates the same risk. Of its twelve development families, only midpoint, parse_int and split had positive maximum margins under the recorded control results. Its invalid trial independently disqualifies it.

### Reproducing the diagnostic without a model

The 99-row replay used the code under `/home/evaluator/panel02/controller/eval-train`. To reproduce it, read `panel02/matched/plan.json` and the 99 `trials/*/*/result.json` records under the evaluator home. Pass them to `campaign.report(plan, rows)`. The result matched `report.json`'s comparisons exactly. For each case below call `calibration.assess` on those comparisons with zero unknown spend. Work in memory and never write a synthetic result back to the run.

| Diagnostic change to the previous row | Positive families / non-ties | Sign tail | Assessment |
|---|---:|---:|---|
| Unchanged measurements | 2/2 | 0.25 | Fails cost and signal |
| Give each probe row the matching baseline token count | 2/2 | 0.25 | Fails signal |
| Make every probe row pass at that cost | 4/4 | 0.0625 | Fails signal |
| Add one artificial independent development family with 0/3, 0/3 and 3/3, all at 100 tokens per attempt | 5/5 | 0.03125 | No reasons returned by the assessor |
| Fail the first probe repeat on protected cpp_version | 5/5 | 0.03125 | Blocked by retention |

These are decision tests only. The `calibration.py` SHA-256 starts with `7e900bad9c97` and the `comparison.py` digest starts with `df821d5bd8db`. No synthetic trial counts toward readiness. The evaluator's eight built-in controls all passed on the clean run. [Those controls](../eval_suite/calibration.py#L15) test ranking and selection. They do not establish that a particular development panel can pass the family test.

## Most viable sequence

1. **Fix how the agent uses the 16,384-token window.** Keep the instructions, relevant code and latest test evidence. Give an ordinary reply the space left after counting the actual input. Preserve explicit recovery settings through the evaluation proxy. Verify the model can edit, test and submit after a long exchange. Reproduce the intervals and hex-value failures in isolation and resolve any missing evidence before collecting baseline data.
2. **Separate the local objective from token accounting.** Measure verified functional success, repeatability and retention. Use token counts to diagnose lost context and waste. The local policy proposed below would allow greater total usage when quality improves. Apply it consistently before collecting fresh evidence. Keep the existing statistical threshold and all independent grading and isolation checks.
3. **Verify the repaired system end to end.** Check a short request, a near-full request, recovery and a multi-call edit with testing in the isolated worker. Confirm provider counts, reasoning settings, output room, final submission and independent grade. Replay unchanged, improved and regressing outcomes under the selected objective. Verify that missing usage and invalid worker results block readiness. Keep the old receipts unchanged.
4. **Measure variation before committing to a panel.** Use a separate pilot of the same build twice on public tasks, with randomized order. Calculate the best possible signal for each planning sample. If even perfect outcomes cannot pass, expand the sampling frame with independently sourced repairs. Estimate how often a plausible effect would pass using paired resampling by family. Five clean wins are a mathematical minimum with no negatives, not a recommended sample size. With one negative, six wins give 0.0625 and seven give 0.0352. More repeats help estimate variability but do not add independent families. Freeze a fresh panel before scoring any candidate. Never drop difficult cases, relabel related bugs as independent or reroll controls until they suit the probe.
5. **Use one intervention with a demonstrable effect.** First test the existing header-link and inline-warning fix against the original behavior on previously recorded header regressions. Confirm it preserves the correct body and linkage on a two-source build. This is a positive control for detecting a known failure. Closely related header cases remain one family. An intentionally weakened baseline cannot qualify a release. For actual readiness, use the real incumbent and one manual improvement motivated by failures observed under the full-window policy. If the remaining failures share no mechanism, collect a broader public workload before choosing the intervention.
6. **Run a locked calibration once the design has a credible chance.** Use an isolated baseline, identical copy and manual candidate, with identical model, context policy, tool permissions, worker image and grading. Require complete metering, reproducible successes on development and retention, no observed losses or violations, a control that does not qualify, and a gain exceeding measured variation. A failed run stays failed. If the controller cannot reliably detect a known gain, revisit the measurement design before attempting automated search.

**Why this order.** The full-window policy changes the baseline. Measure variation and remaining failures under the settings we intend to keep. A stronger agent might solve much of the old panel, leaving too few independent opportunities to demonstrate another improvement. If so, broaden the public workload before freezing a fresh test. Keep the same policy across all three runs so that the manual change is the only difference under test. A valid comparison can still reject a weak change.

## How the local window works

One call asks the model to produce a reply, which can include a tool request. The server holds information about earlier tokens so the next token can depend on them. This working state occupies memory. On the PC the configured capacity is 16,384 tokens per active sequence. There is no refill interval. Waiting changes nothing.

- With 12,000 input tokens, at most 4,384 remain for reasoning and output. If the model writes 4,000 tokens and the next call includes everything, only 384 remain before adding new instructions or tool results.
- If Codebox saves the edit and sends only 6,000 relevant tokens next time, 10,384 are available for generation. A saved file remains on disk. The model needs its contents supplied again to use omitted details. Reusing cached prompt computation can save work but the retained text still occupies context.
- In `/home/codebox/effort01/stageA/trials/cpp_ceiling.2.medium-4096/trace.jsonl`, nine consecutive calls used 39,183 tokens in 60.6 seconds. The largest input plus reply was 6,732. A thousand calls of 12,000 tokens could process 12 million in total if the harness permits them. No single call would see all 12 million.
- The pilot's 1,024 and 4,096 settings capped individual replies. The 128,000 experiment budget counted input and output across calls. In [kernel_run.rs](../../crates/codebox-rig-adapter/src/kernel_run.rs#L742), fewer than two windows remaining triggers a final answer without tools. That can end tool use after spending more than 95,232 tokens. These limits are software choices independent of the server's window.

**Local policy.** Preserve useful input first. Allow the remaining window for ordinary replies and permit natural early stopping. Save edits, decisions and test outcomes outside the active window. Keep the current task, necessary interfaces, changed code and latest diagnostic visible. Remove superseded logs and duplicate reads before summarizing. Retrieve omitted details on demand. Check whether the model rereads files or loses constraints. Keep timeouts, cancellation, bounded retries and checks for repeated actions without progress. Local inference still uses memory and time.

## What the local pilot taught us

The live llama.cpp service reported build `b12556-50518b64c` and `n_ctx=16384`. Its command line selects Qwen3.8-27B GSQ RCO IQ3_XXS MTP, one slot. [Qwen's model card](https://huggingface.co/Qwen/Qwen3.8-27B) gives the base model a native 262,144-token window. That number does not describe this server's allocated memory. [llama.cpp's server documentation](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md) describes the template and tokenization endpoints. On the same test message, the live default and xhigh rendered identically. Medium and disabled reasoning rendered differently.

The pilot binary's SHA-256 matched the digest recorded in `/home/codebox/effort01/stageA/plan.json`. Summing prompt and completion usage in each of the 84 `trials/*/trace.jsonl` files reproduced every total in `results.jsonl`. The independent regrade in `/home/evaluator/runs/effort-regrade-iHsW3i5N/summary.log` says “regraded 84 mismatches []”. This checks grading. The initial runs used the host and harness counters, outside the isolated evaluator. Each setting had four tasks and three repetitions, ordinary routing and the recovery profile.

| Setting | Passed | Total tokens | Total minutes | Median seconds per attempt |
|---|---:|---:|---:|---:|
| Default 1,024 | 9/12 | 474,480 | 14.0 | 63.9 |
| Medium 1,024 | 6/12 | 358,255 | 12.1 | 60.6 |
| Low 1,024 | 7/12 | 445,221 | 12.5 | 52.0 |
| Off 1,024 | 7/12 | 682,098 | 7.1 | 32.4 |
| Default 4,096 | 11/12 | 922,791 | 32.7 | 149.6 |
| Medium 4,096 | 12/12 | 1,043,364 | 34.4 | 163.6 |
| Low 4,096 | 9/12 | 806,913 | 28.5 | 149.4 |

Every reasoning level tested at both ceilings improved in this sample. At medium, midpoint and integer parsing each went from 0/3 to 3/3. The other two tasks stayed at 3/3. Default at 4,096 was one pass behind medium. No result identifies a universally best reasoning level.

I checked all 24 medium-effort traces in `/home/codebox/effort01/stageA/trials` against `results.jsonl`. At 1,024 tokens, all six failures and none of the six passes had an unanswered call at the reply limit before the first edit or write request. At 4,096, one attempt had that pattern and still passed. This makes early cutoffs worth addressing. It does not establish that they caused every failure or that a full-window run will pass calibration.

**The next gain may come from handling history.** Medium at 4,096 generated 97,040 tokens and processed 946,324 prompt tokens. Of the increase over medium at 1,024, 91.4% was input. This includes repeated context and may include cached tokens. It does not mean 91.4% of the extra time went to prompt processing. Eight of twelve episodes spent at least 96,000 tokens, the point near which the current runner stops offering tools. Log how often that cutoff prevents testing.

Of 147 medium/4,096 calls, 121 used fewer than 1,024 output tokens. Three reached 4,096. At midpoint, 2,615 input tokens left room for 13,769 output tokens. At integer parsing, 12,169 left 4,215. Both produced empty replies, and both tasks ultimately passed. The third, lower bound, had 11,542 input tokens and produced a write call. All three fit the episode budget. Only midpoint had substantial unused space and no answer. A higher ceiling could save recovery time, but these tasks already scored 12/12.

The four selected tasks establish that the model can use a larger allowance. They do not establish the best reasoning level, a full-window score, or transfer to unfamiliar projects. Use medium as the starting setting for the full-window baseline. There is no need to repeat a 4,096 versus full-window contest.

**Other evidence.** The separate Claude CLI reference passed all 25 single-turn cases in one run. The runner only sent the first prompt of `cpp_followup`, so the result for that task cannot measure multi-turn performance. See `/home/codebox/effort01/claude_ref.py` and `claude1/results.jsonl`. It changes both model and harness, so it cannot isolate a harness gain.

The [boundary case experiment](2026-12-14-boundary-cases.md) passed 4/18 with or without generated tests on the hard pair. The other panel scored 29/32 with them and 31/32 without. Some generated expectations were wrong. Keep this approach out of the first calibration. The Clang overflow replay detected 20 of 27 failed edited submissions and none of eight passing ones in `/home/evaluator/runs/boundary-audit-852OvMrV/clang.log`. If overflow recurs at full context, test whether a reliable compiler diagnostic leads to successful repair. Detection alone cannot show that.

**Protect independent data.** The stopped plan included 16 held-out and 10 validation tasks. Its status file records three results and a fourth interrupted attempt. Keep `cpp_sublist` retired from confirmation. Use the replacement inventory at `/home/codebox/effort01/baseline1-halt/development-only.json`. Its 25 metadata hashes matched the checked files. The 22 development cases allow a descriptive 66-attempt baseline at three repeats once the small checks pass. Report the four pilot tasks separately from the other 18. Keep the three retention cases out of tuning. This inventory has no independent validation panel. Reserve separate validation families for selection and fresh private cases for confirmation. Run multi-turn sessions separately and check every requested turn.

## How the research applies

Regularized Recursive Self-Improvement (RRSI) searches for better code around a frozen model. The selected studies include preprints. Their measurements guide which questions to ask here. They do not predict the outcome on this PC.

- **Test transfer explicitly.** Xia et al., [RRSI, sections 3–4 and Table 3](https://arxiv.org/html/2609.24972v3), report gains of 6.0 and 14.1 percentage points on Terminal-Bench for two frozen models. Corresponding gains on SWE-bench Verified were 1.8 and 2.2 points. The models were Claude and Gemini. These figures illustrate how much gains can shrink on different work. They are poor forecasts for a quantized Qwen model on C++.
- **Keep information from failures.** [Google Research's reference implementation](https://github.com/google-research/rrsi) records the hypothesis, component, change, verdict and measured cost of each attempt. Its [selection code](https://github.com/google-research/rrsi/blob/main/rrsi/selection.py#L75-L109) allows bounded extra cost for gains beyond noise. [Meta-Harness](https://arxiv.org/abs/2603.28052) lets the proposer retrieve prior code, scores and traces. For a 16K model, keep that history on disk and retrieve only relevant development examples. Exclude hidden tests and validation outcomes.
- **Separate a larger allowance from pressure to consume it.** [Snell et al.](https://arxiv.org/abs/2408.03314) found that useful inference allocation depends on problem difficulty in math reasoning. A closer coding study, [Nabi et al.](https://arxiv.org/abs/2611.21614), found a substantial resolution penalty from an enforced budget in program repair. Their intervention concerns overall budgets. Neither study establishes an optimal per-call limit for Codebox.
- **Try simpler context management first.** In [The Complexity Trap](https://arxiv.org/abs/2508.21433), hiding older tool observations roughly halved cost versus raw history in the authors' SWE-agent setting while matching or beating summarization on solve rate. In Codebox, test retaining the current file, latest changes and latest failing diagnostic while dropping repeated older output. Measure rereads and losses of needed evidence.
- **Measure noise and losses.** [On Randomness in Agentic Evals](https://arxiv.org/abs/2602.07150) examined 60,000 trajectories and found single-run scores varied by 2.2–6.0 points. [Wang et al.](https://arxiv.org/abs/2611.07624) found that all 16 evolved agents in their study lost some previously solved tasks. Use identical-build repeats, paired results by task family and a list of lost tasks alongside averages. These studies do not set our noise threshold.
- **Compare against a strong starting harness.** [HarnessOpt-Bench](https://arxiv.org/abs/2608.06301) evaluated optimizers within a fixed budget on a held-out test partition. Gains varied with the starting harness and task. Keep recovery fixed across arms unless it is the single intervention under test. A result against the old 1,024 baseline would conflate recovery, budget and reasoning.
- **Plan the sample around a useful gain.** [Adding Error Bars to Evals](https://arxiv.org/abs/2411.00640) explains how to plan a paired comparison. Choose what would matter in practice before collecting confirmation data, then use the pilot spread of paired family differences to size that comparison. If the available families cannot distinguish a useful gain, report the uncertainty and expand the workload.

## Before enabling automated search

**Request fidelity.** In a simulated request through the real evaluation proxy, an explicit 512-token limit with reasoning disabled reached the mock upstream as 4,096 with medium reasoning. The model template on this server distinguishes those modes. The direct pilot and an isolated run may therefore ask for different behavior. Match ordinary, recovery, verification and final-answer calls end to end. The check above demonstrates the override in the proxy. It does not prove the override caused a historical failure.

**Local scoring policy.** This policy is proposed. The current quality objective rejects increases in total or family-weighted tokens. Change that rule before local calibration. Verify that a more accurate candidate using more tokens qualifies when every other criterion passes, a cheaper candidate with a regression fails, and a tie cannot win through token savings. Continue checking for missing usage and invalid requests. Preserve the separate cost-sensitive policy for experiments that explicitly request it. Recalibrate under the new objective.

**Review eligibility.** The present comparison requires a protected task's lower confidence bound to reach zero. With three attempts and alpha 0.05, the comparator was tested with a synthetic protected task going from 0/3 to 3/3. Even before further multiplicity adjustments its lower bound was −0.787. A 3/3 tie was unresolved. A perfect tie stays unresolved at any finite sample because the bound subtracts a positive amount. The confirmation path propagates that uncertainty and retains the incumbent. This blocks a review recommendation separately from permission to search.

Keep every measured loss visible and blocking. Separate a deterministic requirement that known fixes still pass from a statistical claim about future reliability. A candidate with observed ties can be queued for human review with uncertainty explicit only under an explicitly revised policy. Leave automatic adoption disabled. If formal non-inferiority is required, choose the smallest tolerable risk before testing, size the panel accordingly, and retain the incumbent if the data cannot support it.

**What counts as recursive improvement.** The existing program can test several alternatives from a common starting point. A second proposal can learn about the first through feedback, but it starts from the same source. For an experiment that compounds changes, keep a separate experimental branch. After an accepted change, start the next round from that version. Record its parent, hypothesis, diff, numbers and rejection reason. Test each change against both its parent and the original reference to detect slow deterioration. Use only development feedback in this loop. Lock the shortlist before consulting validation, then confirm one finalist on untouched work. If the search stalls, explore a different component or test removing one whose contribution is unclear. These are the parts of [the published implementation](https://github.com/google-research/rrsi#rrsi-regularized-recursive-self-improvement-of-agent-harnesses) I would adapt.

**First round.** At the time of inspection the evaluator lacked the default `rust:1-bookworm` image and both default offline Cargo registry directories. The panel02 controller directory had no Git checkout. Supply a pinned source repository, frozen build inputs and an offline builder, then rebuild the unchanged baseline through the candidate path. Confirm it matches the evaluated source and profile. After readiness, try one general patch, review for benchmark-specific logic before scoring, and require locked validation and independent confirmation. Keep the original baseline for rollback. Only let accepted development changes become parents in later experiments after that process works.

## Proposed implementation sites

Paths below are relative to `/home/codebox/src/codebox-rs`. Line numbers refer to the inspected working tree. Refresh and hash the evaluator copy separately. Its campaign and worker files differ.

- [eval-train/eval_suite/calibration.py](../eval_suite/calibration.py#L113), `assess`, lines 113–131. Report the maximum achievable margin per family and best attainable sign tail in the planning diagnostic. Verify the four-win failure, five-win synthetic success and protected regression above. Keep simulated results outside `calibrate` and `require_ready`.
- [eval-train/eval_suite/token_proxy.py](../eval_suite/token_proxy.py#L333), `_reserve` and `_relay`, lines 333–349 and 388–399. Separate ordinary generation policy from special calls. Use exact remaining context for local generation. Remove the cumulative spend cutoff from this local policy. Test the 512-token replay and both observed empty replies. Keep exact counts and enforce the per-call context limit.
- [crates/codebox-rig-adapter/src/kernel_run.rs](../../crates/codebox-rig-adapter/src/kernel_run.rs#L755), `RequestLimits::fit`, lines 755–775. Split the input reservation from maximum generation. Today `capacity.saturating_sub(output)` shrinks tool evidence as the ceiling rises. Preserve [kernel_recovery.rs](../../crates/codebox-rig-adapter/src/kernel_recovery.rs#L260) line 260, `Reasoning::Off`. In `affords_a_tool_call` at line 742, ensure accumulated usage alone cannot force the model into a final answer under the local policy.
- [eval-train/eval_suite/workers.py](../eval_suite/workers.py#L165), `solve`, lines 165–199, and [campaign.py](../eval_suite/campaign.py#L141), `plan_from`, lines 141–184. Record and forward the policy independently of the reservation. The current desktop plan requires a ceiling below the window. Record effective request settings in the trial evidence. Accept a local accuracy objective without a fixed per-reply cap or cumulative token ceiling.
- [eval-train/eval_suite/calibration.py](../eval_suite/calibration.py#L53), `controls`, `assess` and `audit`, lines 53, 93–101 and 150–192. Test that higher token spend alone cannot veto a local quality gain. Audit each request against its actual window and keep independent usage checks.
- [eval-train/eval_suite/comparison.py](../eval_suite/comparison.py#L65), `compare`, lines 65–81 and 111–125, and [campaign.py](../eval_suite/campaign.py#L393), `execute` and `run_campaign`, lines 393–404 and 431–463. Distinguish observed preservation, statistical uncertainty and eligibility for human review. Test perfect ties, clear gains and a single loss through confirmation. For the local objective, remove token vetoes and cost confidence requirements from `compare` at lines 109–124 and the cost vetoes and ranking preference in `select` at lines 349–366. Keep the quality and regression checks.
- [eval-train/rrsi_loop.py](../rrsi_loop.py#L143), `search`, lines 143–175 and 186–245. Bind the source to the calibrated baseline and screen proposed diffs before evaluation. The code currently passes `feedback[-2:]` and uses `shutil.copytree(base, root / "project")` each round. For repeated improvement, retain searchable history, track the best score and noise, and advance only an accepted experimental parent. Preserve a fixed independent reference. Align the proposer objective at line 203 with verified accuracy and preservation of solved work.
