# Unchanged CodeBox on fresh C++ repairs

December 15 and 16, 2026. Read the [selection rationale and research](fresh-repairs.md). This is a development measurement. The tasks share two projects, have reduced interfaces and expose the editable files. They cannot measure full-repository navigation, audio timing or general C++ performance.

## Local decision before the switch to Luna

**Stop expanding the workload.** We saw one wrong submitted edit. Eighteen missing edits swamped it. The earlier decision to allocate three pairs per problem before verifying delivery wasted time. For the local baseline we need to measure the harness that can actually continue work.

| Original build | Passed edits | Failed edits | Missing edits | Completed | Passed edits with no handoff |
|---|---:|---:|---:|---:|---:|
| Row mapping | 6 | 0 | 0 | 6 | 5 |
| Weighted search | 0 | 0 | 6 | 6 | 0 |
| Corpus lifetime | 0 | 0 | 6 | 6 | 0 |
| Slot selection | 2 | 1 | 2 | 5 | 1 |
| MIDI overlap | 0 | 0 | 4 | 4 | 0 |

The first three rows are the original paired block. The last two were chosen later. The second block stopped early because of its cost. Across both blocks the bookkeeping totals are 8 correct edits, 1 incorrect edit, 18 missing, 1 interrupted with unknown cost and 2 never started. Only two tasks produced edits. Submitted accuracy is 8/9 and end-to-end code success is 8/27 on completed attempts. Six correct edits also finished without a handoff. There is no estimate of submitted accuracy on the three tasks without changes. Do not pool these blocks to estimate future performance.

## How much time could Luna save?

The [archived Luna study](../reports/2026-12-15-luna-72.md) has 72 rows for CodeBox in `trials.csv` with `setup=rig`. Include missing submissions. The `seconds` column sums to 1,684.69 seconds. That is a mean of 23.4 seconds and a median of 17.45. Ten problem blocks ran concurrently. This is time per attempt, not the elapsed duration of the batch. The historical runner measured generation and tool time before independent grading.

Across the 27 completed local attempts, the corresponding recorded trial times totaled 7,421.424 seconds, mean 274.9 and median 241.94. Local trial time includes verification. Summing just `latency_ms` in each trial's provider log gives a mean of 272.0 seconds. Grading overhead cannot account for the timing gap.

Luna at low effort through the read-only CLI could submit a fenced solution. Local coder at xhigh had to change the project. The problems, permissions, transport and effort differed. Luna looks useful for short development checks. Only a matched comparison could quantify the speedup on these requests. A separate Luna baseline would need the same on-disk editing contract. No model change or external transfer was made.

## Paused local follow-up

The owner stopped the patched MIDI diagnostic on December 16. Two restarts were observed before interruption. Delivery remains unverified. The steps below are historical. The active proposal is the [Luna Low baseline](luna-baseline.md).

1. Verify the fix on the existing MIDI overlap request. One trial only, unchanged xhigh and ten-minute deadline. Record whether another context actually opened, an edit reached disk, the grade and the final user outcome. Keep this selected diagnostic out of baseline estimates.
2. If a harness defect blocks progress, trace that request and address the defect before another panel. A model that spends its entire budget without issuing any usable action still needs diagnosis.
3. Once delivery works, freeze one build and worker. Give each of the same five tasks one attempt, one at a time. Stop for invalid evidence or a recurring delivery fault. Keep all five in the planned denominator and show unrun work. Do not mix a partial sample with a completed one. The old per-task medians sum to roughly 24 minutes. Five solver deadlines allow up to 50 minutes plus qualification and grading. Continuation may raise the cost.
4. Report delivery, correctness, time, tokens, context restarts and completion without handoff by task. Require evidence of correct and incorrect submitted code, and inspect the exact unmet requirement. A mixture of perfect submissions and absent edits gives no evidence of headroom on code quality. Check variability separately with preselected duplicate attempts and include successful as well as unsuccessful tasks. Keep diagnostic repeats out of the original pass. Only proceed to sensitivity after reproducible errors and strengths are evident across tasks.

## First study

**Reject this sample for comparing the correctness of submitted repairs.** The two builds produced identical grades in all nine pairs. Every submitted edit passed. The remaining twelve attempts exhausted the available output space before delivering a change. A score of 6/18 would conceal that split.

| Task | Baseline | Identical copy | Edits submitted | Provider tokens | Attempt seconds |
|---|---:|---:|---:|---:|---:|
| SequenceTree row mapping | 3/3 | 3/3 | 6/6 | 1,274,188 | 1,977 |
| Kit-Cat weighted search | 0/3 | 0/3 | 0/6 | 176,381 | 1,322 |
| Kit-Cat corpus lifetime | 0/3 | 0/3 | 0/6 | 141,362 | 1,356 |

Baseline used 911,461 tokens across nine attempts and 304 thousand per verified pass. The copy used 680,470 and 227 thousand per pass. The total was 1,591,931 tokens across 179 calls and 4,655 attempt seconds. There were no invalid assignments. Five of six passes also ended without a handoff to the user.

The twelve failures ended with `finish_reason=Length` and `needsYou`. Ten final calls produced 11,127 to 12,074 tokens. The other two produced 6,261 and 7,120. This occurred both when an entire method was missing and when a working implementation needed a lifetime fix. It does not establish what the model would have written. The two families with potential gains give a best possible one-sided sign probability of 0.25 under the existing assessment. That is insufficient even if all future repairs were perfect.

**A passing grade hid a user-facing failure.** In `chord_rows.2.baseline` the public example, sanitizer test and independent grading passed. The stop gate objected to style in `/tmp/nrm_test.cpp`, then the next call ended at the length limit. In `chord_rows.0.control` and `chord_rows.1.control` the gate reported syntax errors after scratch tests had been removed. The eleven calls after those two holds cost 125,444 tokens and 138.3 seconds of inference. This measures work after the holds. Savings from a change remain untested.

## Playback study stopped early

Evaluator `runs/playback.iWpwU95k`, plan `97c63b7aad2d2b4b1232396e9c36b8081e809bd852bbb28154f0057d029a0c95`. Nine completed attempts used 774,911 tokens and 2,766 seconds. `audit-closed.py` verified the six unchanged workspaces, regraded the three edits and reconciled provider and trace totals for all nine. `slot_choice.0.baseline` was interrupted and the last MIDI pair was skipped. See `STOPPED.md`. There is no completed paired comparison.

The submission for `slot_choice.0.control` passed the public example and failed the private check at line 30. When every slot contained the other kind of voice, it compared by requested kind instead of the kind actually present. The final response also ran out of room. The file exists, so the result is a failed edit.

The exact edit refused at trace index 5 of `slot_choice.2.baseline` passed both clean regrades in `blocked-edit-review`. The trial itself delivered no edit. The alternative history was never credited. The edited file's hash starts `4a54ae2ccd16`. See `review.py` and `review.log`.

## Reproduction

In the evaluator account see `runs/fresh-cpp.HLY6PPXE/paired`, plan fingerprint `ee9dc00fd3aab72fc60e9d38b8f8f4e183cbf46f193ff1d47ec59021849a0bac`. Each trial's result gives the code grade. Check the submission and verifier log, then the last trace record and `output.jsonl` for the turn outcome. Count the calls following each held response in `usage.jsonl`. Sum provider input and output once per call. Include attempts without edits. The controller rechecked usage and grades in `planning.json`.

Both studies used ordinary routing with no candidate profile, the same pinned binary, model and worker image, the full 16,384 context, xhigh, a 600-second task deadline and zero retries. The 4,096 fitting reserve does not cap the reply. Each task received three randomized pairs. Task order was seeded. Sampling was not. The binary digest starts `5163bd177690`, model `63f29a2189a6`, worker `4cedb84385b4`. See frozen plans for full hashes. The grader rejected each original and an incomplete solution that passed the example. Both the historical implementation and an alternate passed.

## Harness checks on existing work

The guard for moving a block had read a continuation of a conditional expression as a new method called `=`. It used to treat a line with a parenthesis and a scope qualifier as a definition. The revised check inspects actual C++ function definitions. The project gates also used to scan temporary files outside the project. The tool catalog advertised `refactor.encap` in a worker without the command.

In evaluator directory `runs/continue.mFxFDyqq/replay-b9e967fc`, a scripted replay offered the exact edit refused in `slot_choice.2.baseline` to the patched release. The edit applied unchanged. The same extraction command returned permission denied under the old worker. The new refactoring call extracted a helper from a scratch project and the compiler accepted it. Both used an unprivileged user, no network and no added capabilities. The updated image ID starts `15d74b92f8b4`. The public check passed. The subsequent removal of a scratch test caused no issue. Project style checks still flagged the playback edit. This replay checks tool behavior only.

For a local empty length cutoff the old opt-in recovery needed one file read, no edits and a single retry with reasoning off. The new local continuation reuses Rig's review, prepare and conversation APIs. On each cutoff it stores a checkpoint in session history, records it as a system event and starts a fresh model context. The same task retains the original request, earlier constraints, workspace, changed paths, recent activity, feedback, permissions, configured effort and remaining budget. It can repeat without a fixed count. No private reasoning is copied. The model may have to reread files. A model that repeatedly exhausts its output can still reach the task deadline.

## Implementation record

Changes live in the development PC checkout. The guide is also available on the Mac.

- `crates/codebox-rig-adapter/src/kernel_recovery.rs`, `continue_local` and `resume_history` save the handoff and keep the latest segment in every subsequent outgoing call.
- `crates/codebox-rig-adapter/src/kernel_run.rs`, `add_harness`, `write_prompt` and `fit` enable local continuation, record each restart without counting a new user prompt and preserve reasoning at the deadline.
- `crates/codebox-rig-adapter/tests/kernel_run.rs`, `local_context_restarts_keep_work_and_charge_each_cutoff_once` covers two reads, one edit, three cutoffs, the final response and provider totals.
- `crates/codebox-rig-adapter/src/kernel_guardrails.rs`, `project_path`, `edit_verdict` and `note_changes` scope C++ project checks to resolved project paths.
- `crates/codebox-rig-adapter/tests/kernel_guardrails.rs`, `temporary_cpp_outside_the_project_never_holds_a_completed_repair` checks existing and removed scratch files.
- `crates/codebox-guardrails/src/lib.rs`, `MovedBlockCheck::check` uses tree-sitter member bodies and tests both qualified expressions and real extractions. `crates/codebox-guardrails/Cargo.toml` and `Cargo.lock` reuse the workspace grammar and parser.
- `eval-train/docker/Dockerfile.refactor` installs CodeBox and dependencies from offline wheels. The image fields of `baseline.example.json`, `calibration.example.json` and `campaign.example.json` use this worker.
- `eval-train/eval_suite/workers.py`, `verify` returns `missing_edit` when the submitted tree has no net change. `solve` separates a failed worker process from incorrect code.
- `eval-train/eval_suite/comparison.py`, `edit_counts` separates passed, failed, missing and invalid records and calculates conditional accuracy and submission rate.
- `eval-train/eval_suite/baseline.py`, `summarize` includes audited counts per task and across the run.
- `eval-train/eval_suite/campaign.py`, `execute` stores counts by arm. The plan parser supports xhigh and defaults to it for local accuracy. A missing edit remains a completed assignment.
- `eval-train/plan_calibration.py`, `measure` writes audited counts by arm alongside paired results.
- `eval-train/eval_suite/calibration.py`, `audit` rechecks unchanged submissions and recognizes legacy outcomes without rewriting them.
- `eval-train/tests/test_baseline.py` checks local defaults, the rate denominators and a fully regraded run with no submissions. `tests/test_calibration.py` distinguishes an unchanged tree from a wrong edit.
- `eval-train/build_cpp_components.py` extracts the five cases from pinned Git history. `check_cpp_components.py` grades original, reference, faulty and alternate implementations in isolation.
- `eval-train/guide/fresh-repairs.md` records the research, case selection and audit of earlier feedback. `guide/transfer.md` retires the earlier problem lists.
- `eval-train/guide/README.md`, `guide/decisions.md`, `guide/local-baseline.md` and `evaluation_decisions.json` record the evaluation order, why delivery comes first and what evidence would change that decision.
- `eval-train/EVALUATION_PLAYBOOK.md` documents component qualification, worker construction and reporting. `docs/EVALUATION_METHODOLOGY.md` explains effort, deadlines and the two denominators.
- `README.md` and `docs/ARCHITECTURE.md` describe continuation and the project boundary. `docs/INTEGRATION_AND_EVAL_ROADMAP.md` puts the observed faults before further sampling.
