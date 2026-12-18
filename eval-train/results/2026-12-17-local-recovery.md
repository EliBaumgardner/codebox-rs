# What changed after the local overnight run

December 17, 2026. The active PC checkout contains the development changes. The installed release and the frozen overnight study are unchanged. Keep search held.

## What the receipts establish

The evaluator kept the earlier 141 starts in `runs/local-night.ZAcrfaTc`. Its 140 valid outcomes and one invalid reservation retain their original grades. Nine slots were never started. The [overnight decision](../guide/decisions.md#earlier-decisions-and-other-study-scopes) explains the incomplete comparison. The two copies disagreed on 13 of 43 matched outcomes, so require repeat and control evidence before interpreting a small change.

New evidence is under the evaluator's `runs/local-validation.akKhUEo7`. This was targeted debugging on already exposed development cases, with no model changes, training, private confirmation or replacement attempts in the original run. The original plan limited generation to 240 seconds per solver with the first work window ending at 145 seconds and the public verification window at 205. The new workers retain those deadlines, the 16,384-token context, xhigh effort outside special calls, and the same 804-token ordinary write reserve. Inspect the per-run manifest for binary, profile, compiler image and service identities.

## Three separate failures

1. **A stuck submission stopped unrelated tasks.** The original bank reader at `2.bank_scan.control/submission/bank_scan.hpp` lines 22 to 44 repeats the loop without consuming a partial record. In `saved/2.bank_scan.control`, two independent executable timeouts now produce a failed grade, tagged `example_timeout` in `timeout.json`. The reference implementation passed twice in `saved/bank_scan`, and the same process continued to the canvas and loader cases. In [workers.py](../eval_suite/workers.py), only a grader's disposable copy of the generated launcher receives the executable deadline. The shell maps program failures, including a voluntary exit 124, away from the [timeout utility status](https://man7.org/linux/man-pages/man1/timeout.1.html). Different stages or conflicting outcomes are inconclusive. No inference about why a program timed out follows from the status alone.
2. **Completed reasoning could leave no edit.** The overnight critical routing case spent 99.6 seconds before its first required read and ran out of room for an edit. The workspace case changed a header, truncated a second edit and reverted the header. [Rig's required worker](../../crates/codebox-rig-adapter/src/kernel_required.rs) now uses the provider's zero reasoning ceiling on predetermined worker reads. Its review system consults Rig 0.47.2 `CompletionResponse::cut_off_calls`, defined in rig-core/src/completion/request.rs lines 468 to 473. Only a length cutoff on an unfinished edit or write qualifies. [Correction::prepare](../../crates/codebox-rig-adapter/src/kernel_correction.rs) offers one concise recovery with the original deadlines. It never executes a partial argument string. After an ordinary successful public check, an optional review can answer or change the named source. There is no additional search for build tools.
3. **Passing tests could miss incorrect code.** The saved loader release test passed twice originally. The separate original and instrumented checks distinguish successful publication from retaining cancelled data. In `saved/1.analysis_handoff.checked/assessment.json` the functional pass remains, and the lifetime check reports retained samples. The old two canvas failures still failed and the old passing control passed. The first new canvas edit passed both original checks but assigned the minimum to both ends for the first node. The single-node check reproduced the defect twice, while reference, alternative and earlier control passed both runs. The local [additional check](../efficiency/verification.py) withholds verified delivery on a mismatch or unresolved check. No additional test source or verdict enters the solver. Native answer status still requires human review for factual accuracy.

## Targeted live checks

The first development worker, digest prefix `8231a57a`, used unrestricted review after the public example. A scratch path collision stopped its initial setup before inference. The separately recorded `diagnostic2` ran a successful doubling probe and the following tasks once each.

- **critical_routes** used 2.96 seconds for the required read. The next call ended for length at 98.6 seconds. A zero-reasoning call delivered a complete change by the next observation at 124.1 seconds. The submission then aborted in both checks with a memory corruption diagnostic. The handoff was held.
- **workspace_scan** read both targets in 2.79 seconds. Both files changed, but the header combined in-class declarations and duplicate definitions. The two compiles failed. The handoff was held. This case did not exercise the new cutoff branch.
- **canvas_move** exposed the single-node gap described above and a string of unsuccessful refactor tool lookups after the example passed. This motivated the narrower review. The intermediate result predates the new supplemental test. Preserve it separately from the new assessment.

The revised worker, digest prefix `eff6dc1c`, limits optional review to named edits or an answer. A low disk check prevented a launch before inference, so the operator used temporary memory for the new run and archived its receipts in `review-worker`. The doubling probe passed. The canvas repair corrected a compiler error and passed the public example. In `review-worker/canvas_move/submission/drag.cpp` the first node contributed both coordinates but later nodes contributed only the old minimum and new maximum. Both independent grades failed the negative drag. The native reply was a printed shell call. The evaluator marked the answer for review and denied verified delivery. This case went through compiler correction, so it cannot demonstrate the optional review's effect.

Scripted kernel tests covered recovery with and without a landed sibling, a clean answer after the public example and an optional edit followed by a recheck. The complete workspace, boundary check, per-package Clippy and 448 Python tests passed. Clippy still reports warnings in existing code. The first full checks exhausted temporary build capacity. The successful reruns used split temporary storage, one Rust build job and stripped test binaries. The developer account kept logs in `scratch/local-night-verification.2Kbf64wF`.

## Manual positive controls

The evaluator kept independent copies in `manual/<task>/` with a source diff in `manual.patch`, a link to the original receipt in `control.json` and two grader logs. All six passed twice. Canvas and loader also passed their supplemental checks. These are hand repairs after inspection, excluded from every model count.

- In canvas_move, accumulate both the old and the new point for every moved node.
- In analysis_handoff, capture the owner and request weakly and check the active identity under the lock.
- In workspace_scan, keep definitions in one translation unit, reconcile blocked paths before recovery and replace existing exports.
- In critical_routes, compare iterative reachability after excluding each originally reachable vertex.
- In bank_scan, advance past invalid candidates, defer incomplete ones and retain only the unconsumed suffix.
- In orphan_voice, record each removed voice's own walk and erase all matching voices in one pass.

## Scope of the evidence

[Budget forcing](https://arxiv.org/html/2501.19393v1) varies reasoning time on mathematical problems. It does not show that suppressing reasoning improves C++ design. Here the restriction targets calls with a predetermined action or interrupted arguments. Reject it if actions fail or verified repairs regress. [EvalPlus](https://arxiv.org/html/2305.01210v2) stresses plausible programs using additional inputs. The singleton witness tests a specific initialization problem and can be challenged with alternate valid implementations. It does not prove all group moves or all loader behaviors correct.

Do not promote based on these checks. Require matched fresh tasks with complete authorized edits, retained independent passes and verified handoffs, both repeats, bounded latency and token use. Check per-task regressions against control disagreement. Reopen timeout handling on any healthy program misclassified as stalled or a failed environment counted as a submitted error. Reopen additional verification on a false acceptance, rejected valid alternative or inconclusive probe.
