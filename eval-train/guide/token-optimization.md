# CodeBox token optimization plan

For current Luna repair defaults and rollback use the [December 17 production decision](luna-production.md#production-repair-default). The studies below retain their original settings.

[The cross-study completion audit](../results/2026-12-17-completion.md) reproduces the notice, compact and lean arm totals on separate schedules. Check both sides of shared failures and report any loss of a verified delivery. Keep the current latency holds. Do not combine the percentages.

[Budget interruptions](../results/2026-12-17-checkpoint.md) and [early C++ rule disclosure](../results/2026-12-17-gate-notice.md) tested separate mechanisms. Check final answers on every newly answered failure, using the actual submission and claims. Keep the [clean review study](../results/2026-12-17-luna-prefix.md) separate. No combined effect has been measured.

December 16, 2026. The first diagnostic uses this frozen plan. See [implementation and operation](#implementation-and-operation) for the runner and [decision history](decisions.md) for the current hold.

**Goal.** Reduce the cost of a verified C++ repair while preserving correctness, working edits, useful answers, speed and safety on unfamiliar repositories. Publish Luna results as soon as they are ready. Let local coder finish independently and compare the findings afterward.

## 1. Fix the comparison before touching prompts

Use a new study ID and separate output directories for each model. Keep the stopped local study closed. Preserve the December 16 release, the original paired evidence and all existing cost and promotion rules. This plan authorizes no production change, model training or open-ended search.

Start with the active PC in `/home/codebox/src/codebox-rs`. Record the installed release, actual binary digest, working changes, evaluator and worker image hashes, task manifest, model identity, effort, speed, tool policy, seed, concurrency, deadlines and spend limits. Use one pinned guarded executable for both arms wherever possible. If a change requires recompilation, build a matched control and verify the only behavior difference is the proposed change.

Keep three identities distinct. The deployed executable is the production reference. The original adapter is the historical Luna comparator. The state-aware adapter is the development control for new Luna changes. It improved delivery but remains on hold. Compare each change against its immediate control, then check any finalist against the unchanged production workflow.

## 2. Make the first checks free of model calls

1. Reconcile the saved `runs/luna-paired.bNyMYdB6/study` ledger against each completed CLI event and independent grade. Retain unrun entries. Verify the original totals below before trusting a new report.
2. Use scripted Rig turns in `crates/codebox-rig-adapter/tests/kernel_support/mod.rs` and the evaluator tests in `eval-train/tests/test_luna_cli.py` and `test_paired_workflow.py`. Cover malformed operations, denied writes, empty replies, interrupted runs, changing files, follow-ups, and passing examples with broken behavior. Assert the same tool permissions, operations, checks, failure details and handoff.
3. Capture prompt segments before and after each change on saved successes and failures. Attribute repeated bytes to tool schemas, history, current files, observations and wrappers. Count discarded content and subsequent rereads. Bytes are diagnostic. Only provider usage establishes token savings. A replay tests mechanics and cannot award a new model pass.
4. Discard an ineffective change before spending live calls. A change must remove its targeted duplication or ambiguity and pass all controls. Leave checks, user requirements, reasoning settings and authorized capabilities intact.

## 3. Measure the right quantities

The historical comparison used 48 task families with three draws per arm. It measured an adapter change on a fixed panel. Neither arm establishes results for a new build.

| Saved measurement | Original CLI adapter | State-aware adapter |
|---|---:|---:|
| Verified repairs / assignments | 99 / 144 | 118 / 144 |
| Wrong edits / missing edits | 28 / 17 | 26 / 0 |
| Verified with an answered handoff | 95 | 112 |
| Fresh input | 2,432,964 | 2,499,196 |
| Cached input | 4,438,845 | 7,560,162 |
| Output | 164,115 | 159,115 |
| Total tokens | 7,035,924 | 10,218,473 |
| Estimated Standard credit equivalents | 9.244 | 10.127 |
| Estimated credit equivalents per verified repair | 0.09337 | 0.08582 |

For Luna at Standard speed, use the published [credit rates](https://help.openai.com/en/articles/12642688-chatgpt-rate-card-for-plus-pro-and-business) as a comparison proxy. Save the rate date and actual speed alongside each report.

```text
fresh = input_tokens - cached_input_tokens
raw = input_tokens + output_tokens
estimated_credits = (2.5 * fresh + 0.25 * cached_input_tokens + 12.5 * output_tokens) / 1_000_000
cost_per_pass = total_cost_across_all_attempts / verified_passes
```

Count cached input once. Do not add reasoning already included in output. Reject missing, negative or contradictory counts. If speed or rates are unknown, leave the credit estimate unavailable. A zero pass count makes cost per pass undefined. Include failed attempts, clarifications and side calls in costs. Keep incomplete usage visible. Estimates cannot establish a subscription percentage or remove the raw-token hold.

For local coder, report provider input, generation and total tokens, model seconds and elapsed seconds per pass. Also report context restarts, length stops, tool calls before the first edit and wasted calls after a hold. There is no Luna subscription charge for local inference. Never convert local tokens to Luna credits or compare the two tokenizers directly.

For both tracks show per-assignment cost, totals, verified passes, verified passes with an answer, wrong, missing, invalid, timed out and unrun counts, median and tail latency, and every protected regression. Track the total cost of testing separately from the estimated cost of using each version.

## 4. Freeze a small first batch

Use six development families, one from each of audio, concurrency, plugin state, UI, API and builds. Choose by a recorded seeded shuffle within each area before viewing candidate scores. Keep the same six requests, starting files, public commands and private graders on both tracks. Qualify fixtures against the starter, a broken fix, the reference and another correct solution. Grade every submission twice in clean isolation. Include a callback-lifetime case where an ordinary pass can hide a delivery-order bug in the regression controls.

Compare two narrow interventions independently. Neither may contain task names, project-specific answers, expected errors or grader output.

- **Shared change.** When an identical full read is already available in the model's current context, keep one authoritative copy and retain the path, read event, status and source version. Keep the raw trace intact. Invalidate on edits, deletion, renames, compaction, rollback or uncertainty. Keep partial reads, changed text, diagnostics and failed actions. Never skip a required read or change tool execution. Implement at the model request boundary appropriate to each transport.
- **Luna-only change.** Resolve the competing tool instructions in `cli_driver.rs::render_compact_tool_catalog`, `luna/cli_host.py::worker_prompt` and `paired/delivery.py::prompt`. Present one typed work order with a single catalog. Preserve execution state, read-before-write, the worker's exclusive execution role, explicit blockers, the existing one-time clarification and the final answer. Measure commentary and local tool attempts. Hiding a message after generation saves no inference.

In the archived traces, 388 of 394 revised reads matched the starter. That does not establish that each copy can be dropped on a later turn. Commentary occurred in 110 revised calls and four original calls. It correlated with more tokens without proving causation. Keep the final review intact. Twenty-two incorrect revised submissions completed the example.

## 5. Build and test the autonomous runner

This is implementation work for the next phase. The current `luna/protocol.py::validate` requires 48 families. The paired audit in `paired/run.py` assumes the new arm alone uses repair state. Reusing those labels would confound the comparison.

1. Add a separate development runner and manifest. Reference the qualified full panel by digest and select only the predeclared pilot rows. Keep existing validators and historical replay unchanged. Support two state-aware Luna variants and a state-aware control, plus two local variants. Assert from recorded requests that only the intended change differs.
2. Give each model its own persistent controller, lock, budget, journal and report directory under the evaluator's fresh run root. Keep the authenticated Luna broker on the Mac and the local worker on the PC. Never send credentials or private tests to solvers. Do not run two local inference jobs concurrently.
3. Implement a durable sequence of prepare, qualify, reserve, execute, grade twice, reconcile and publish. Write a unique reservation before dispatch. Flush usage, outcome, remaining budget and next action after every assignment. Check locks and reconcile unfinished work on reconnect. Resume only untouched assignments under an identical manifest. Preserve interrupted attempts without replacing them.
4. Test disconnection after reservation, duplicate delivery, missing counts, grader disagreement, stale sessions, job contention, depleted budgets and a stalled local worker with mock providers. Prove the other track can publish independently. Pause both only for a shared integrity or resource fault.
5. Before live work verify available disk and RAM against the measured peak of the trial and build, including retained artifacts. Record available CPU and grader capacity. Separate workers and stagger compilation to avoid contaminating timing. If they contend, prioritize Luna grading and queue local work between assignments. Preserve contention flags and remeasure latency under matched conditions before making a speed claim.

The following ceilings are proposed for discovery only. Freeze them before launch. They limit exposure and cannot establish statistical equivalence. No auto-purchases, fallback providers, unplanned retries or automatic expansion beyond this batch.

## 6. Start both tracks independently

### PC local coder, background

- Reserve the idle local endpoint under the evaluator account. Check storage and actual model identity. On December 16 the PC returned a healthy service, but the system volume had about 3.2 GiB free and NVIDIA monitoring reported mismatched driver and library versions. Check readiness again. Do not delete other work or restart the host automatically. Verify streaming counts, context capacity and actual inference with `CODEBOX_EVAL_DESKTOP=1 python3 check_desktop_model.py` in the pinned evaluator. Record throughput. Pause this track on a failed check.
- Start one new unscored delivery probe on a development repair. Inspect the actual file, first edit, public check, independent grade and handoff. The earlier study lost 12 of 18 submissions to output exhaustion. If the probe cannot deliver an edit or cannot be metered, publish the trace diagnosis and stop local dispatch. A wrong but delivered edit is a valid observation.
- Use `local_accuracy`, coder at xhigh, a 16,384-token window, 4,096-token reply reserve, no forced output or episode token cap and zero retries, following the active evaluation methodology. Preserve the 600-second solver deadline for this diagnostic. Run the ordinary local control and shared change once each per family. Randomize paired order and run serially. Six pairs plus one delivery probe allow at most 130 minutes of solver time, excluding provider check, setup and grading.
- Stop for repeated missing delivery on both arms of a family, an invalid grade or a resource fault. Save the unresolved failure. Do not reduce reasoning effort in the middle of a comparison. Publish a separate local report as soon as this controller stops.

### Luna Low, fast result

- Verify the Mac CLI, effective speed, signed-in route and matching PC worker against the frozen plan. Keep the prior authentication arrangement and low effort. Verify delivery once per arm on a separate unscored fixture. Stop this track if any probe cannot deliver or report usage.
- Run one control, one shared change and one work-order change per family. Balance the six possible orderings across the six families. Use a fresh session per assignment and record cache behavior and block order. Run no more than 18 scored assignments plus three probes. Use the existing 240-second solver deadline, 200,000-token reference per attempt and 45-minute wall limit for this track. Freeze concurrency to fit available isolated workers before launch.
- Meter every call, including probes. The CLI reports usage after a call. A started call can cross the reference. Stop new dispatch on an overrun, missing usage, budget exhaustion or unstable grades. Drain active work and flag the hold. Never convert an overrun into a passing budget result. Use 4.2 million raw tokens as the aggregate reference for 21 attempts and stop earlier if the authorized subscription budget is smaller. This is a dispatch limit with possible in-flight overshoot. Verify the included allowance before launch. Stop on quota exhaustion and never fall through to purchased credits.
- Publish the Luna report immediately, including failed probes or an incomplete batch. Save a short list of changes worth independent testing. Leave the local controller undisturbed.

## 7. Decide what advances without fitting the panel

The pilot is diagnostic. Keep a candidate for more study only if the targeted mechanism changed, measured cost per verified repair fell, and no new correctness, delivery, safety or latency concern remains unexplained. Report all differences even when an aggregate improves. Where passes are absent, diagnose delivery and stop. Do not tune wording to individual failures.

For each retained change, predeclare a fresh paired design and a finite funding limit. Estimate required families and repeats from unchanged-run variation. Simulate no change, meaningful harm, overrun and true savings at the proposed sample size before spending. If a meaningful regression cannot be excluded at that budget, record an inconclusive result. Freeze the accuracy and latency tolerances from the engineering requirement and prior variation before opening scores. Do not treat a nonsignificant difference as equivalence.

Use a fixed final look for efficiency. Randomize order within family and pair by model, task and block. Calculate uncertainty by resampling whole families, retaining all repeats. Recompute the ratio of total costs to total passes in each draw. Treat zero denominators as unresolved. Account for all planned comparisons. Require the upper confidence bound on the cost ratio below one, accuracy and answered delivery within the predeclared preservation bounds, latency within its bound, and no protected regressions or outstanding cost holds. This proposed efficiency analysis is separate from the existing paired gain test.

Preserve the five previously declining families as diagnostic checks. Keep the two saturated exercise sets for retention only. Keep related commits, near duplicates and follow-ups together. Lock one finalist before an independent evaluator opens fresh private families from real repositories, including ordinary repairs, multi-turn work, builds, lifetime and concurrency. Compare against both the development control and the deployed workflow. Report the incumbent whenever confirmation fails. Leave production qualification, approval and rollback requirements in force.

## 8. Review the local result when it arrives

Write `luna/report.md` and `local/report.md` independently, each with its manifest hash, exposure, interrupted slots, per-family outcomes, paired changes, costs and limitations. Save `comparison.md` after both have terminal status. Preserve the original Luna report.

Match only common family IDs and intervention definitions. Compare the percentage change from each model's own control in cost, time, delivery and correctness. Describe which failures each model avoided or introduced. A local context restart and a cached Luna prompt have different costs. Never pool the two pass counts or infer model superiority from unlike transports.

- If both improve, prioritize the shared mechanism for independent confirmation on each.
- If only one improves, keep the proposal scoped to that model. The Luna work-order change has no local counterpart.
- If results conflict, inspect the saved traces and check for truncation, cache loss, missed edits or timing interference. Freeze any new hypothesis under a new study ID.
- If either track is blocked, publish what completed and identify the missing comparison. Record the evidence and reopening conditions in the active PC guide and decision log. Stop at the report. No automatic release.

## Sources for the next run

The active PC holds `eval-train/guide/decisions.md`, `paired-result.md`, `paired-screen.md`, `component-results.md`, `local-baseline.md` and `promotion.md`. Read `eval-train/EVALUATION_PLAYBOOK.md`, `docs/EVALUATION_METHODOLOGY.md` and `docs/REMOTE_DESKTOP_RUNBOOK.md` for workload selection, local limits and transport. Check [OpenAI usage and speed settings](https://learn.chatgpt.com/docs/pricing) before reusing credit estimates.

## Implementation and operation

The bounded pilot is implemented in the active PC evaluator. Preserve this design for replay. A different intervention, sample, model, runner or limit requires a new study. The production worker and release gates stay unchanged.

1. Stage a reviewed copy of `eval-train` in a fresh evaluator directory with the released executable and pinned image. The ordinary developer account must never receive credentials, private workspaces or test answers. The Mac host needs the same Python modules as that snapshot and a ChatGPT CLI login. Read the operator guide and verify the installed release hash, disk and RAM, controller lock, served model path and model file digest. Keep the CLI at default Standard speed with user configuration ignored. The CLI can attest to the request and final counts, but does not attest to the backend model snapshot or effective speed.
2. From that snapshot run the following offline checks. Substitute the immutable earlier study directories and image digest. The read replay reconstructs individual observations against saved final files. It cannot reconstruct full historical wire prompts. The precision analysis resamples 45 historical unchanged pairs of repeat vectors with 5,000 seeded draws. Random swaps are at family level. The shifted scenarios study an illustrative ten percent cost decrease and ten percentage point quality loss. They are diagnostic stress tests. A zero empirical overrun rate is no guarantee.

```sh
python3 -m efficiency.audit "$PAIRED_STUDY"
python3 efficiency_replay.py "$PAIRED_STUDY" segments.json
python3 efficiency_precision.py "$INVENTORY" precision.json
python3 -m efficiency.prepare run ./codebox-rig "$IMAGE_DIGEST"
```

3. `efficiency/prepare.py` validates all 48 canonical public development packs and qualifies the six chosen by seed 20261216 in isolated workers. It records the current executable and checks the starter, reference, alternative and deliberately incomplete edits. The three unscored Luna checks and one local check use an independent integer repair. `efficiency/run.py` pins a separate schedule and control identity per model. `efficiency/context.py` handles exact reads and the single catalog. `efficiency/transport.py` meters provider calls and verifies model-facing request hashes. The Mac renders the variant through `luna/cli_host.py`. `efficiency/audit.py` verifies receipts, metering and submitted edits. The original 48-family runner is unchanged.
4. For an authorized batch use `python3 drive_efficiency.py "$OPERATOR" "$ABSOLUTE_SNAPSHOT" both --revision "$MODEL_SHA256"` on the Mac from the matching directory. The wrapper checks the subscription limits and blocks known paid overflow. It runs each model as an independent job. For long unattended local inference use a persistent evaluator terminal with the model reserved, run `CODEBOX_EVAL_DESKTOP=1 python3 check_desktop_model.py`, then `CODEBOX_EVAL_DESKTOP=1 python3 -u -m efficiency.run run local --revision "$MODEL_SHA256"`. In this arrangement select `luna` instead of `both` on the Mac. Keep the Mac broker online. A third persistent evaluator terminal can run `python3 efficiency_report.py run --watch` to verify and publish each result on completion. The first study used this separate-process arrangement.
5. Read `run/<track>/status.json` and the trial receipts. The worker deadlines are 240 seconds for Luna and 600 seconds locally. Each track dispatches serially. The reference of 4.2 million Luna tokens covers all 21 attempts including the three probes. The 45-minute deadline, individual overrun, evidence checks, storage reserve and delivery conditions may stop the work earlier. Intervention activity is measured in request bytes for Luna and counted input tokens locally. In local raw ledger records the input field labelled `fresh` represents all provider input because the local meter does not split cached input. Never apply Luna pricing to those records.
6. When disconnected, check the live controller and locks before restarting. An identical invocation validates existing receipts, preserves an interrupted reservation and stops on that evidence gap. It cannot replay a consumed slot as a new first attempt. A terminal hold cannot be bypassed by dropping a row. When a track fails during readiness, diagnose that prerequisite separately. Use `python3 efficiency_report.py run` for an offline refresh. It publishes Markdown reports, JSON summaries, descriptive family intervals and a matched comparison for terminal tracks. Never merge incomplete results with a later study.

The six-family screen and the separate historical precision model authorize no follow-up inference. The release path still requires complete independent evidence. Keep exploratory screens separate from the independent gain and production decisions.

## Luna pilot evidence

On December 16, `runs/token-pilot.Iqophf3z/run/luna` completed 18 scored trials and three delivery probes. See the evaluator's `report.md`, `summary.json`, `uncertainty.json` and the PC decision log. The executable matched release sequence 1. CLI 0.177.4 requested Luna Low. Each submission was graded twice. All 18 scored assignments delivered edits and answers. No reference crossing or unstable grade occurred. Total exposure including probes was 1,085,386 tokens, about 1.54538 estimated Standard credits.

| Arm | Verified | Raw tokens | Estimated credits | Credits per pass | Median seconds | Maximum seconds |
|---|---:|---:|---:|---:|---:|---:|
| State-aware control | 5/6 | 372,720 | 0.45656 | 0.09131 | 20.5 | 47.0 |
| Shared read references | 6/6 | 270,255 | 0.36370 | 0.06062 | 19.9 | 51.3 |
| Single work order | 6/6 | 350,443 | 0.51858 | 0.08643 | 25.3 | 56.1 |

The control on `onset_delay` only accepted the first sample position in each four-sample hop. The task required the first nonzero sample anywhere in that hop. Its public example passed and the independent check failed. The shared arm produced different code on the identical first prompt. The later removal of duplicate reads cannot explain that first edit. On `trial_walk` the shared change never activated, yet the cost estimates differed by 31.9%.

Read references removed 3,035 bytes on six later requests over five families. Later calls fell from nine to seven and later estimated credits from 0.26412 to 0.17210. Actual requests depended on earlier actions, cache hits and model variation. The longest repair took 4.33 seconds longer. The single work order removed 21,456 bytes but increased total estimated cost by 13.6%. Do not select either for deployment. Revisit the shared mechanism with matched follow-up inputs, fresh families and independently checked timing. The pilot cannot establish equivalence.

The historical checks in `run/segments.json` and `run/precision.json` cover reconstructed reads and repeat variation. Of 394 revised reads, 201 could reference the saved final snapshot and shorten the reconstructed segment. Matching a starter alone would overcount opportunities. In 5,000 random-orientation resamples of 45 historical complete families, even 48 families by three repeats had a central 95% spread near plus or minus nine points for the unchanged accuracy gap. Treat sensitivity estimates as planning diagnostics only.

## Local pilot evidence

The local coder xhigh track finished at 17:34 Eastern on December 16. All 12 scored attempts and one probe completed. The evaluator saved the report in `runs/token-pilot.Iqophf3z/run/local/report.md` and the matched comparison in `run/comparison.md`. The control passed six of six with four answered handoffs. The shared arm passed five with five answered handoffs. Its archive_order attempt reached the output limit without an edit. The cost per pass was 84,969 versus 75,858 provider tokens, but all 53 shared request hashes matched before and after the transformation. No tokens were removed. Attribute neither the observed difference nor the missed edit to the optimization. Check for eligible repeated reads after context fitting on real local traces before spending on another comparison.

## Native read references and matched local baseline

On December 16 the owner requested native duplicate-read removal and a separate comparison of CodeBox with local coder against the unsaturated Luna baseline. In the development checkout use `--deduplicate-reads` or the profile setting `deduplicate_reads = true`. This opt-in changes only requests with two verified copies. The snapshot-assisted Luna study could also use an independent file map. Its savings estimate does not apply directly to the native feature.

A scripted Codex CLI subprocess in a disposable directory ran the Rust kernel with two real file reads. The default final prompt used 8,284 bytes and both opt-ins used 5,642 bytes. Both reads remained in the trace in all cases. The test proves removal of duplicate request text, not a token price or a change in repair quality. Keep the experimental setting off in the benchmark.

Since December 19 (`prompt-cache-20261219`) every route keeps the earlier full copy and replaces the later one. API routes used to keep the newest copy, which rewrote a message near the start of each request and broke the provider's prefix cache. A reference is computed per fitted request and nothing after it drops a message, so its full read is always earlier in the same request.

Study `runs/local-panel.wstSbzaH/baseline` uses the earlier guarded executable beginning `a172ea08`, worker image `15d74b92` and panel digest `7550d578` from `runs/luna-paired.bNyMYdB6/study`. The original 432-assignment inventory used the same executable, image and panel. Its two identical CodeBox arms had 206 verified passes across 288 assignments. The later matched study measured 99/144 original and 118/144 state-aware. Keep those references separate. Plain CLI is outside this comparison.

The separate evaluator runs `compare_local_panel.py` with one shuffled pass, seed 20261229, serial xhigh inference, a 16,384-token context, a 4,096-token reply reserve and the same 240-second solver deadline as Luna. The original local pilot used 600 seconds. A shorter time limit can affect delivery, especially as the local worker reserves finalization time. The service, native tool transport, reasoning settings and adapter context differ from Luna. This measures workflow outcomes under a common deadline. No isolated model effect can be inferred.

The operator verifies the archived qualification, raw CLI receipts and model identity before launch. The independent delivery probe is excluded. Inspect `progress.json`, `report.md` and the individual receipts on the evaluator. A missing edit counts as unsuccessful. Compare correct and incorrect submissions, answered handoffs and invalid or unrun slots separately. The controller holds on broken evidence. Preserve the old ledger on any changed input. No promotion or search follows from this descriptive pass.

The final build's isolated CLI check used a script that explicitly confirmed both reads and a clean scratch home. The prompt fell from 7,431 to 4,789 bytes with both traces intact, again a 2,642-byte reduction. In a separate check the live response classifier held the scripted answer twice for omitting the request criterion. That extra work invalidates a fixed-call comparison of those sessions. Keep the check and its control in the PC development build folder `~/scratch/read-references.0EepHCRA` under `stop-check` and `final-check`. Do not infer live token savings from either check.

## Why local restarts can still end without edits

December 16, 2026. Interim diagnosis of the first ten scored assignments in `runs/local-panel.wstSbzaH/baseline`. Five passed, one submitted an incorrect edit and four delivered no edit. All four missing edits had empty edit lists and no submitted changes in the verifier. None attempted a write or shell command. The control made five automatic restarts across the four assignments. The six submitted repairs had no restart. These are selected observations during the run, not a final accuracy estimate.

| Assignment | First cutoff input | Output used and allowed | Next cutoff output used and allowed | Restarts |
|---|---:|---:|---:|---:|
| build_slice.0 | 3,149 | 4,935 | 1,645 | 2 |
| console_calls.0 | 3,208 | 4,935 | 1,470 | 1 |
| analysis_handoff.0 | 3,535 | 4,900 | 1,295 | 1 |
| rate_bridge.0 | 3,491 | 4,935 | 1,365 | 1 |

The first cutoffs used 8,084 to 8,435 combined tokens in a 16,384-token window. Every first cutoff still had ten tools. No messages were dropped by the exact history fitter on those calls. The final build_slice call had no tools and 512 output tokens. For each assignment compare `trace.jsonl` agent entries with `usage.jsonl` in order, then inspect the restart messages and the verifier log. After normalizing the workspace prefix, all five restarts were followed by reads of the same five files with identical returned text. No hidden reasoning or abandoned patch is available to recover.

`eval_suite/workers.py` reserves 95 of 240 seconds for finalization. `kernel_run.rs` budgets generation at 35 tokens per remaining working second. `kernel_recovery.rs` starts a fresh model view with an activity summary and surviving workspace, under the same deadline. The saved task can resume, but unchanged source bodies are absent from the checkpoint. Read references within one context cannot bridge this boundary.

Keep the running study fixed. Separately test proactive preservation of edit time, then a focused continuation with validated current source and a single small authorized edit when the next action is clear. Preserve read access for uncertainty, permission checks and time for verification. Measure real tool delivery, independent correctness, answered handoffs, budgets and latency including prior successes. Reopen only if missing edits fall without higher wrong-edit or safety failures on fresh families. Verify reasoning controls on this exact server before relying on them.

## Local first edit

December 16, 2026. Development plan for the PC checkout at `/home/codebox/src/codebox-rs`. Leave the installed release, ordinary profile and frozen 48-family run alone. No live improvement has been established.

### What needs fixing

Take `eval-train/luna_cases/build_slice.case:3`. A C++ engineer needs inherited compiler options applied once per target, even on cyclic graphs. The starter returns the root's visible flags. The public API must stay intact. The first useful edit could implement traversal and ordered replacement in `options.cpp`. Treating every local flag as inherited, confusing an empty value with a deletion, or sharing visited state across calls would produce real but wrong edits. Both delivery and independent grading matter.

The [first ten local attempts](#why-local-restarts-can-still-end-without-edits) had four missing edits. All four first cutoffs reached their allowed output at 8,084 to 8,435 combined tokens, with ten tools and zero dropped messages. A failed generation with no text or executable action does not expose how many tokens were reasoning. The first 16 scored assignments in the later interim report had eight passes, one wrong edit and seven missing edits. Only the first four missing edits have this specific trace diagnosis.

- `eval-train/eval_suite/workers.py:192` computes `finish = min(timeout // 2, config.get("shell_timeout", 60) + 35)`. With the study settings, 95 of 240 seconds are set aside for the final shell action and answer. At most 145 seconds remain before the working cutoff.
- `crates/codebox-rig-adapter/src/kernel_run.rs:812` uses `saturating_mul(35)`. At 141 working seconds left the entire generation gets 4,935 tokens. The 4,096-token input-fitting reserve does not force reasoning to end. The interactive launcher does not impose the evaluator's timer.
- `crates/codebox-rig-adapter/src/kernel_recovery.rs:168` says “Check current file contents before editing.” In `resume_history` at line 197 the new view retains the request and latest segment. Five restarts led back to the same five reads. Increasing context or deduplicating within a single segment would leave this first cutoff unchanged.

### 1. Make a complete tool call possible within the current deadline

Implemented in development. Use `eval-train/turn_profiles/edit-reserve.toml` only on the candidate arm. The profile has one positive integer, `edit_reserve_tokens = 804`. It changes neither permissions nor routing. Keep the same binary in both arms.

In `kernel_run.rs:866`, `reserve_first_edit` runs after request fitting when a write-enabled turn still has an edit or write tool, a successful read since the current request and no tracked changed lines. It leaves tool choice to the model. For a 4,935-token reply the requested reasoning ceiling is 4,131. A shorter allowance can bring the ceiling to zero. A tool call, plain text, formatting and the end-of-reasoning marker all share the remaining space. A read, a question or an incomplete edit is still possible. No tool is forced and no partial JSON is executed.

The profile requires local `openai` / `coder` with a base URL, `CODEBOX_CONTEXT_WINDOW` and either `CODEBOX_MAX_OUTPUT_TOKENS` or the worker's `CODEBOX_REPLY_RESERVE` plus `CODEBOX_EVAL_FINISH_BY`. No cap is added on initial discovery, read-only turns, explicit reasoning-off calls, final-answer-only calls or after a tracked edit. The exact full-window meter in `eval_suite/token_proxy.py:429` subtracts any additional loss of output space from the reasoning cap and logs the effective value. Deadlines, per-call totals, context size, verification and guardrails stay in place.

**Provider check.** The PC reported `b12556-50518b64c`, one slot, and low, medium and xhigh template levels. Its [server parser](https://github.com/ggml-org/llama.cpp/blob/b12556/tools/server/server-common.cpp#L1641-L1680) treats effort and the numeric limit separately. [Sampler initialization](https://github.com/ggml-org/llama.cpp/blob/b12556/common/sampling.cpp#L322-L329) needs recognized start and end markers. The [s1 paper](https://arxiv.org/abs/2501.19393) motivates testing a bounded thinking phase. Its math results cannot predict C++ edits.

Rig 0.47.2 provides request editing in `rig-harness/PLUGINS.md:190` and `rig-core/src/completion/request.rs:1299` exposes `additional_params`. Its typed llama.cpp budget mapper at `src/providers/openai/options.rs:1059` says “llama.cpp sets a reasoning budget per server, not per request”. Use Rig's extension field for this server build. No replacement transport or loop is needed.

**Separate direct-client correction.** Rig's `src/catalog/spec.rs:556` clears unsupported options. The unlisted coder alias defaulted to no reasoning support. The raw control omitted explicitly requested xhigh. `kernel_models.rs:127` now uses `ReasoningSupport::Unknown` for the unlisted local coder so the served template validates the level. Both arms now send xhigh when requested. The evaluator already supplied missing effort at `eval_suite/token_proxy.py:361`. This direct-client finding does not explain the earlier scored failures.

### 2. Check the mechanism before scoring

The PC evidence directory is `~/scratch/edit-reserve.iQgpGYlI`. The development binary SHA-256 is `9699f4e4baf8d3ae40f38a20719d64370e05b2d5b822782ce0a0c945365364b0`. The working tree was based on `9951f1e` with existing local changes.

- `size.py` used the PC's template and tokenizer without requesting generation. It rendered both existing fixes per family as a single assistant turn with full-text edit calls, including framing. Measured sizes were 369 and 299 for build_slice, 524 and 551 for console_calls, 697 and 804 for analysis_handoff, 741 and 739 for rate_bridge, 205 and 256 for host_status, 311 and 291 for orphan_voice. These are examples, not minimum patch lengths. A 565-token comparison value came from the longest first edit call in 12 older reasoning-off attempts in `~/effort01/stageA`. It covers eight of these twelve examples. The 804-token diagnostic covers all twelve. Neither is an optimized setting. Keep references and grading code out of model inputs.
- `wire2.log` through `wire4.log` capture real CLI requests to a scripted HTTP responder. Both final arms loaded tools, read five files, applied the same supplied alternative implementation without a style-disallowed comment, ran the public check and passed a separate grade. The candidate's third request carried ten tools, xhigh, 4,900 total and 4,096 reasoning tokens. Its next request had no cap on reasoning. The control had the same total on that third call and no reasoning cap. This verifies transport and tool execution only. The response classifier gave no verdict. Do not count either as an answered model success.
- The first script skipped tool discovery. That run cannot verify the intervention. Its stop gate also caught the comment. Preserve it as a negative control. The Rust tests include failed reads, read-only policy, other models and the post-edit request. The meter test covers tighter context, zero room for reasoning, malformed budgets and the unchanged receipt format.

**Next live check.** Wait for exclusive use of the local slot after the frozen baseline. Use a fresh run ID. Pin the binary, model digest, controller, worker image, task hashes and profiles. Reuse the isolated local worker and normal routing. Run a disposable small C++ repair with and without a deliberately short diagnostic reasoning ceiling. Check provider usage, a completed tool call, disk diff and executable result. Require evidence that generation actually leaves reasoning before the total limit. Inspect token counts or phase boundaries without saving private reasoning. An accepted field or rendered template alone is insufficient. If ignored, stop the comparison and inspect the server's start and end markers and sampler activation. Do not change the shared service.

**Verification record.** On the PC, `cargo test --workspace` passed 385 tests, excluding a nested child invocation from the count. `cargo xtask check-boundaries` passed. Both required Clippy runs finished with existing warnings. `python3 -m pytest -q tests` in the evaluator environment passed 249 tests. The external target needed the checkout's scripts linked beneath it for the bridge discovery test. From the PC checkout, `python3 ~/scratch/edit-reserve.iQgpGYlI/wire.py repeat1` runs the saved scripted check in a new scratch folder. Use a new folder name per run. This script never requests generation.

### 3. Decide whether to continue

Once the live check works, compare no reserve, 565 and 804 on the six exposed development families above. Use two shuffled blocks with a separate identical no-reserve control in each block. That is 48 attempts, at most 192 minutes of serial solver time at 240 seconds each, excluding setup and grading. These selected families can diagnose the mechanism only. Freeze their order and seed in a new manifest before launch. Keep xhigh, the 16,384 window, 4,096 fitting reserve, normal tools, worker deadline and grader fixed. No retries or new prompts. Keep the stopped local study closed.

For every attempt record the first successful read, requested and effective output and reasoning limits, dropped messages, tool count, time to first attempted write, first on-disk diff, rejection reason, rereads, restarts, check outcome, handoff, grade, elapsed time and provider tokens. Match the first write to the diff and independent grader. A proposed change in text earns no credit. Separate missing, incorrect, correct, invalid and unrun cases. Report answered passes and cost per verified pass alongside all-attempt totals.

Advance to fresh-family confirmation only if a candidate reduces missing edits and raises verified passes against both controls, preserves previously successful repairs and answered passes, introduces no extra wrong edits or safety violations, and respects the original time and cost holds. Investigate conflicting blocks and invalid evidence. Prefer the smaller intervention if tied. Estimate variation and simulate the paired decision on the completed evidence before sizing independent confirmation. Use the existing release process for any default change.

### 4. Handle remaining failures separately

- **Repeated reads after a cutoff.** If they still consume the repair opportunity, change `kernel_recovery.rs::checkpoint` and `resume_history` under a second profile. Use Rig's read facts to carry only complete exchanges for files revalidated inside the project by current content hash. Drop stale, partial, oversized, failed or ambiguous batches. Keep the original request and constraints. Retain normal read access and refit the exact request. Test a file changed outside the harness, a changed working directory, a repeated cutoff and a previously landed edit. Compare recovery alone against the same first-edit profile.
- **Complete edit rejected.** Inspect argument parsing, stale old text, write scope and the specific guard result. Repair that failure without bypassing the check. If an edit lands but tests fail, classify it as incorrect code.
- **Good edits followed by failed handoffs.** Inspect shell duration and the final-answer-only calls separately. Measure actual last-check and answer durations before reconsidering the 95-second reserve. Avoid changing the timer, prompt, context and recovery in the same comparison.

## Delivery diagnostic

**Original evidence.** The frozen `runs/local-panel.wstSbzaH/baseline` finished all 48 repairs. All 21 missing edits had no write attempt and hit a first output limit at 8,143 median and 8,598 maximum combined tokens. There were 24 passes including 21 answered passes and three wrong submissions. All 48 receipts and the unscored probe were checked. These are single draws.

**Development run.** `runs/edit-delivery.kGOGr7LB` uses the qualified six families from the first-edit plan. We verified the served model file digest beginning `63f29a2189a6`, build `b12556-50518b64c`, worker image `15d74b92`, panel `7550d578` and binary hashes before starting. Use the frozen evaluator snapshot for replay. The [playbook](../EVALUATION_PLAYBOOK.md#reproducing-local-delivery-diagnostics) covers new runs. Both comparisons have two randomized blocks with seed 20261216, isolated workers and independent grading. Each starts with two unscored repairs. A control must reason before the first edit. The stress profile saturates the reserve to request zero reasoning on that edit. The stream must have zero reasoning text and a complete tool call below the total limit. Both files must pass. The first live pair passed, with 62 versus zero reasoning characters on the edit calls.

- The main study uses executable `7180b129` and manifest `fa7a0d46`. It compares the ordinary profile, identical control, 565 and 804 reserved tokens. The intervention applies after reading, before a tracked edit, within the existing reply ceiling.
- The follow-up uses executable `1092a617` and manifest `ed3381ed`. Its arms are ordinary, retained source alone and timing alone. Run it if the first comparison still has restarts with repeated reads. Keep all arms in each study on its own executable. Neither study changes the service or production launcher.
- On the first 45 baseline assignments the maximum observed last-shell gap was 1.272 seconds. The final baseline had 28 such gaps with the same maximum. The ceiling in whole seconds is two. This is the time from one model completion to the next request excluding its generation, including harness overhead. It does not bound future builds. The timing arm keeps 35 seconds for the answer and up to 60 per shell command. It makes 203 seconds available before the working cutoff instead of 145. As the turn approaches second 205 the shell timeout shrinks, with a one-second minimum. The same 240-second outer limit holds. A late command may time out. Inspect failures before any broader use.
- The tool trace identifies failed tool calls. `efficiency/transport.py` records stream phase counts and changed paths at request boundaries. First diff is the first observation of an on-disk difference, an upper bound on landing time. Shell gaps include observation delivery and prompt counting. No private reasoning is recorded in the phase files.
- The selector requires fewer missing edits, more passes, no family losing passes, no reduction in answered passes, no more wrong edits, and no increase in total provider tokens or empirical 95th percentile latency against each concurrent control. Check safety and valid grading separately. The 95th percentile for twelve attempts is the slowest attempt. A development result cannot authorize deployment. Limit any subsequent comparison to a new manifest.

### Why a delivered edit can still fail

The first 48 diagnostic assignments and both unscored probes were replayed against their receipts. With twelve draws per arm the two identical controls each missed six edits, with six and four verified passes. The 565-token profile had one miss, five wrong and six correct. The 804-token profile had zero misses, five wrong and seven correct. Its 719,772 tokens exceeded both controls (493,388 and 418,018), and it lost one orphan_voice pass against each. Keep both settings opt-in. The controls themselves differed on correctness. These six exposed families do not establish general performance.

The [server](https://github.com/ggml-org/llama.cpp/blob/b12556/tools/server/server-common.cpp#L1666-L1680) can end a reasoning block. It does not require an edit. The model can spend the resulting space on other tools or explanatory text. In the developer build `kernel_run.rs:962-970` checks `changes.is_none_or(|c| c.touched_lines().is_empty())`. The cap can disappear after a header alone changes. Compare the following evaluator receipts in `reserve/` with the submitted files. Times measure from worker preparation to the next observed diff.

- `2.build_slice.small` made two write attempts. The first stopped mid-argument at 1,995 total output tokens, with 457 visible characters beside the tool call. The second replacement omitted `compile` while the example still called it. The write check preserved the original. Neither a larger context nor waiving that guard would supply the missing function.
- `1.rate_bridge.reserve` first changed a file after 116.5 seconds. The header declared `step` and `cubic`, but `convert.cpp:31,45` called them without definitions. The independent build failed to link. `2.rate_bridge.reserve` first changed a file after 127.7 seconds, following three unknown refactor requests. Only the header changed and the source still used the old fields. The next call used all 630 tokens. Neither run performed the public build after the write.
- `2.analysis_handoff.reserve` moved the shared pointer into `current` at `deliver.cpp:16`, captured the emptied pointer at line 21 and dereferenced it at line 22. The public example crashed. The worker obtained an AddressSanitizer trace identifying that line, then used its final 560 tokens without a correction.
- `1.analysis_handoff.reserve` passed the visible two-success example. The submitted `deliver.cpp:10,25` initializes the first failure to -1 and takes the minimum with nonnegative indices. The sentinel can never change. `check.cpp:34` caught it. `1.orphan_voice.reserve` also passed the example. After swapping a voice into the removed slot at `orphan_voice.hpp:10`, the loop at line 7 advanced without checking the replacement. The example has only one orphan. The independent check caught adjacent removals. Both had answered handoffs.

These are concrete mechanisms in saved attempts. They do not establish that terminating reasoning caused a particular wrong implementation. On the failed orphan_voice draw, total output for the edit was only 1,260 tokens against a 4,096-token reasoning ceiling. Inspect which limit was active before attributing any error to it.

The next development hypothesis is to reserve time through an initial build and one correction when checks fail, while allowing a genuine blocker and ordinary reads. Track header and source consistency together. Use executable boundary cases derived from the public contract when a simple example passes. Keep independent grading cases inaccessible to the worker. Reopen only on a new, prospectively sized comparison that reduces wrong and missing results without sacrificing delivered successes, safety, latency or cost.

### Conditional check and correction

**December 16, 2026.** See [the completed comparison, interrupted follow-up and separate smoke result](../results/2026-12-16-local-delivery.md). The owner stopped the follow-up. Leave its reservation intact. The following behavior is opt-in on a separate isolated single-prompt local worker. No comparison using it has been launched.

- At the start of a worker, preserve both existing clocks. Generation for the initial edits stops at the original working cutoff (second 145 of 240). The controller keeps the last 35 seconds for an answer. Only the trusted evaluator can select the check and editable file list. It sends a list of flat C++ files from the qualified task, never a general command.
- The worker takes a hash of each target and `check.sh` before the turn. After a completed batch of tools, `kernel_correction.rs::prepare` requires write permission, the C++ backend, a tracked change, a new on-disk diff against that snapshot and an allowed shell check. It skips repeated checks on the same state. A changed checker or invalid target prevents an automatic correction. Check output and current source are data. No independent grading inputs enter the request.
- The same local worker runs `sh check.sh` through Rig's process launcher with the worker output and time bounds. The existing launcher removes secrets. The check runs synchronously before the next inference in this single-turn headless worker. Each invocation is bounded by 60 seconds and the time to second 205. A passing check keeps the normal working deadline.
- A nonzero check result offers a single correction reply with only ordinary guarded `edit` and `write` calls on the listed targets. This can cover both a header and source. It uses the remaining time to second 203 for generation, preserving two seconds for another check and 35 for the final answer. This is an upper allowance, subject to actual clock, throughput and context fitting. At less than 512 available output tokens the correction is skipped. The live model receives the public diagnostic and current complete editable texts that fit in a 4,096-byte excerpt budget. It requests reasoning off on that one call to favor a complete edit, as in the existing boundary-case correction. A model can still decline or run out of space.
- After a correction batch, recheck the same protected script, then allow a tools-disabled answer up to 512 tokens. The guard rejects unrelated calls and further correction attempts. A remaining failure is recorded as an unresolved check with a stop finding even if the model says it is done. A time limit, missing script or failed recheck never counts as a pass. The independent grader remains authoritative.
- For a future measurement, `local_delivery.py --mode correction` pairs the 804 profile and an identical copy against that same profile with conditional correction. Use a new run directory and the [playbook](../EVALUATION_PLAYBOOK.md#reproducing-local-delivery-diagnostics). Require enough real failed checks to exercise the mechanism. Review wrong edits, missing edits, answered passes, guardrails, time and token use against both controls. A public example that passes on an incorrect implementation will not activate this mechanism.

### Focused first edit

The owner identified delivery as the primary question. Compare the authorized submission bytes with the original, then separately inspect incorrect code and the final answer. A refused tool call does not imply that the task submitted nothing. Passing the public example does not establish correctness.

The first setup run `runs/local-check.W1dsOPdF` stopped before scoring. Its stress probe found the source with search and edited it before calling read. The cap thus never activated. Keep that run on hold. In the new snapshot the unscored prompt in `local_delivery.py::delivery_probe` explicitly requests a separate read before editing. Both probes still have to pass the same checks. All scored tasks, solver binary digests, budgets and assignments matched the original plan.

The earlier worker missed `1.analysis_handoff.checked` in `runs/local-check.UmpPGgk8`. Its third call used all 4,900 output tokens. The meter recorded a 4,096-token reasoning ceiling, 3,372 visible characters and zero tool chunks. Visible text qualified as an answer under Rig's `turn_delivered_no_answer` rule. No restart followed and there was no diff for the post-edit check. Output space is not a guarantee of an action.

Only the new opt-in local correction worker with the reserve enabled addresses this case. A truncated text-only reply after a successful read and an edit offer can continue once with the remaining original working time. The outgoing conversation drops that unfinished reply, keeps the request and reads, and asks for one complete batch of edits or a blocker. The same task paths, verification, guardrails and accounting remain active. A repeated cutoff cannot start a second focused retry. An unchanged workspace is reported as unresolved. Neither a normal stop nor a truncated tool call triggers this text path.

The first live failed-check repairs on the old worker spent 374 of 2,415 and 220 of 2,730 output tokens without reasoning. A revised repair can reason within its existing allowance, with 804 tokens reserved for visible action. It also explicitly checks matching declarations, definitions and callers. The tools-disabled final call keeps reasoning off. The revised comparison changes both recovery behaviors together, so it cannot isolate their individual effects. Check the record of which one activated.

Use the isolated controller in `runs/focus.vUyqUdvB`. It pairs 12 earlier-worker assignments against 12 revised assignments across six families in two shuffled blocks, with the same 804-token profile on both. Keep the unscored replay and setup probes separate. The main delivery criterion is a real change on disk. Also report attempts that reached independent grading, grades, verified answers, cost and regressions. No default change follows from this diagnostic alone.

**Outcome.** [The first-edit report](../results/2026-12-16-first-edit.md) and [receipt audit](../results/2026-12-16-first-edit.json) separate the original 36 attempts from the targeted replay. The owner prioritized making the fix. The planned extra 24 scored assignments were removed from the queue before launch. The 103-second prefix replay recovered a two-file write but the code did not compile. No general gain is established.

**Direct development CLI.** Pass `--turn-profile eval-train/turn_profiles/edit-reserve.toml` to the development build with local `openai` / `coder` and a configured base URL. Outside the evaluator, a write-enabled C++ code turn can retry a visible text cutoff once if an edit tool was offered and complete source reads still match the files on disk. It offers only `edit` on those unchanged project sources. Without a configured per-request ceiling it uses the provider's observed output count for the retry, retaining the 804-token reserve. A normal reply, read-only turn, unknown usage or landed change cannot open this retry. No worker script or new deadline is introduced. The worker-only branch continues to use controller-declared targets and verification.

**Regression evidence.** The Rust directory-listing test previously counted 29 omitted entries on its first call and 30 on its second when the trace was created in between. The test now creates the trace before either listing. The actual listing implementation is unchanged. Keep trace artifacts from changing an input to a repeatability test.

### Required edits

For the current local repair implementation see the [December 17 record](../results/2026-12-17-required-edit.md). A successful source edit is a completion requirement. Once inspection has identified current whole project source, require an edit and validate the actual diff. In a worker, supply only controller-declared public support data. A failed attempt can be corrected without granting new permissions. A second failure can be addressed if the source and diagnostic have both changed and time remains. This policy replaces the earlier one-shot behavior only in the required-edit profile. The older measurements remain frozen.

## Token use at fixed call counts

December 17, 2026. Research note `rig-token-exposure-20261217`. Keep the local defaults and the [installed release with state-aware delivery for Luna repair tests](luna-production.md). No new model runs, implementation or promotion. Start with the cost of a complete, independently correct repair. Cutting off work early can make a failed repair look efficient.

### What the saved data establish

The [paired study](paired-result.md) used a development binary starting with `a172ea08` and CLI 0.177.4. I checked the PC sequence 1 object with `sha256sum` and obtained `a401d9187127ecb23bd65b50e0e6a3a823a560b60b466e83bdb3b66cc1eea294`. The [production check](../results/2026-12-17-luna-production.json) used CLI 0.178.0 and passed one exposed repair. The historical figures below do not estimate current production performance.

The old adapter passed 99/144 and the state-aware one passed 118/144. Verified repairs with answers rose from 95 to 112. The new arm delivered all 144 edits. The [receipt audit](../results/2026-12-17-discovery.md) attributes 3,121,317 of 3,182,549 additional raw tokens to cached input. At unchanged 118 passes, the new arm would need to cut 17.93% of its 10,218,473 tokens to match the old tokens per pass, or 31.15% to match the old total. These are break-even calculations, not expected savings or new release rules.

I checked the Mac copy of `luna-paired.bNyMYdB6/evidence/study/paired-ledger.json` against the [receipt digest](../results/2026-12-17-discovery.json) starting with `49dc57a4d7cf` and verified the scored rows against `look-3.json` using the archived `eval_suite/campaign.py:20` fingerprint. The additional breakdown uses all 288 completed assignments, excluding 288 unrun slots. Rows below are nested.

| Matched task and block | Pairs | Old tokens | State-aware tokens | Difference |
|---|---:|---:|---:|---:|
| All | 144 | 7,035,924 | 10,218,473 | 3,182,549 |
| Same number of CLI calls | 75 | 3,074,426 | 4,255,259 | 1,180,833 |
| Two calls each | 60 | 2,004,686 | 2,580,845 | 576,159 |
| Two calls and both passed | 52 | 1,740,616 | 2,230,532 | 489,916 |
| Two calls, both passed and answered | 51 | 1,707,499 | 2,197,284 | 489,785 |

Reproduce the last row inside the archive with the following read-only query. It returns 51 pairs across 27 families. The state-aware arm used more tokens in 38 of these pairs.

```sh
jq '[.[] | select(.calls)] | group_by(.task,.block)
  | map(sort_by(.arm) | select(length == 2 and all(.[]; .calls == 2 and .passed and .handoff == "answered")))
  | [length, (map(.[0].task)|unique|length), (map(.[1].tokens)|add),
     (map(.[0].tokens)|add), (map(select(.[0].tokens > .[1].tokens))|length)]' paired-ledger.json
```

Even the same task can vary. All three state-aware `arrow_defaults` draws passed and answered in two calls, consuming 32,494, 65,337 and 63,182 tokens. For `frame_clock.2` both arms answered in two calls. The old repair passed at 34,786 tokens. The new one failed at 69,250. The [submission review, line 29](../results/2026-12-17-rrsi-validation.md) identifies the copied callback that lost mutable state despite passing the example. These are retrospective comparisons conditioned on outcomes, useful for diagnosis only. I used the published submission audit and ledger. The local archive lacks the paired per-call event streams and submission files.

The other cost concentration deserves separate attention. The 57 revised attempts taking more than two CLI calls used 6,385,292 tokens. Their matched old attempts used 3,546,422. The difference accounts for 89.2% of the total increase. This grouping overlaps the equal-call analysis. Do not cap repairs at two calls. Of these 57, 43 passed. The [phase counts](../results/2026-12-17-discovery.json) place 3,393,921 tokens in all revised calls between the first and last. Matching the old total solely there would require eliminating 93.77% of that spend without changing any outcome.

### Three independent hypotheses

Prioritize the local worker's mandatory reads. On Luna, diagnose extra processing first and count exact duplicate payloads separately.

**1. Check whether Luna spends extra inference steps preparing each worker response.** First determine whether extra internal steps contribute enough to matter. The [earlier plan](#4-freeze-a-small-first-batch) found commentary in 110 revised calls versus four old ones. The first calls alone added 1,016,160 tokens before any prior worker result could be duplicated. [OpenAI's loop description](https://openai.com/index/unrolling-the-codex-agent-loop/) explains why counting CLI launches misses inference work. In [the pinned CLI source](https://github.com/openai/codex/blob/rust-v0.177.4/codex-rs/exec/src/event_processor_with_jsonl_output.rs#L125-L157), usage comes from `usage.total.input_tokens` and message items carry a phase. Multiple messages do not establish multiple model requests.

Trace the worker from `luna/cli_study.py:96-118` through `luna/cli_host.py:228-255` and `paired/delivery.py:22-52`. Each invocation runs an ephemeral, read-only CLI with shell disabled and a typed output schema. `luna/cli_study.py:70-93` reads one `turn.completed` total. The adapter already says “Your only output is a JSON document.” The [reported schema issue](https://github.com/openai/codex/issues/19816) shows why even a valid intermediate message cannot be treated as final.

A counterexample in `token-pilot.Iqophf3z/run/luna/summary.json` matters. On `puck_mailbox`, control had zero progress events and used 32,703 tokens, while the order arm had one and used 32,642. Both passed in two calls. On `trial_walk` the same contrast was 32,638 and 59,547. The order arm also changed the prompt. `efficiency/audit.py:44` counts messages with phase “commentary”. That count alone is an unreliable proxy for extra inference.

Before trying a prompt change, compare existing `request-N.json`, `cli-N.json` and `usage.jsonl` within identical initial request hashes, client and model. Separate phase counts, tool events, request size, cached and fresh input, output and timing. Preserve missing telemetry as unknown. If the difference tracks actual payload size, unrelated tool work or client variation, deprioritize commentary. If supported, change only the machine-facing instruction to omit progress messages before the final work order. Preserve all operations, blockers, clarification, checks, review and the user-facing answer. Reject if the change only hides events, leaves raw usage unchanged, or hurts delivery. Do not repeat the bundled [catalog rewrite](#luna-pilot-evidence), which increased estimated credits.

**2. Local Rig can perform predetermined inspections before asking the model for a decision.** In the required-edit development worker, `kernel_required.rs:147-180` builds a missing list and says “Read each of these source files now using read with path only”. For this state only, let Rig request those same authorized full reads as one group through its normal tools before the first model decision. Retain individual results, permissions, file facts and trace. Revalidate before writing through `guard` at line 246. Leave open-ended exploration, uncertain scope, approvals, oversized requests and changed files on the existing path. Never fabricate successful reads or supply hidden tests.

In the earlier local pilot, all six controls passed and recorded their first edit at steps 3 through 7 in `token-pilot.Iqophf3z/run/local/summary.json` excluding probes. Those intervening steps can include needed exploration. The frozen panel has 37 single-target and 11 two-target families from `jq '[.tasks[].editable | length] | group_by(.) | map(length)' paired.json`. These are potential opportunities only. Count actual required reads and separate model decisions on current worker traces before estimating savings. The idea could save a planning round even on a single named target, but cannot fix an overlong edit generation. The [local baseline](../results/2026-12-16-local-delivery.md) had 21 missing edits at an output cap. Extra source retention reduced repeated reads from ten to six in the [stopped follow-up](../results/2026-12-16-local-delivery.json) while passes fell from three to two. In the [local pilot](#local-pilot-evidence), duplicate removal changed zero of 53 requests. A [batching report](https://github.com/openai/codex/issues/41450) kept the same checks on a much longer workload. Its savings cannot be transferred to Rig. Reject if decisions were already grouped without a removable call, extra reads or refitting consume the saving, or new failures appear. Keep this distinct from the everyday interactive launcher, which lacks the worker's declared target list.

**3. Luna can show an exact source body once per request.** In `crates/codebox-rig-adapter/src/cli_driver.rs:739-768` the history contains tool results and serialized arguments. `paired/delivery.py:22-24` includes both `request_and_results` and `current_files`. Extend the read-only idea separately to successful whole-file writes. Only replace a repeated payload when one complete, byte-identical copy for that path and version survives in the same fitted request. Use structured events, keep order, status and provenance, and leave the original trace untouched. Keep old text for edits, failures and diagnostics. Invalidate on intervening mutation, ambiguous identity, missing context or a larger reference. Count exact matches after fitting and reject zero exposure. No saved count establishes how often whole writes qualify. The archived `token-pilot.Iqophf3z/run/segments.json` compared reads with final snapshots. It found 201 of 394 reads could be shortened across 104 of 144 state-aware attempts, removing 44,519 segment bytes in that reconstruction. Final snapshots are unavailable at decision time. The prior six-family read pilot removed 3,035 bytes on six requests. The only pass difference originated before the change. Check for cache disruption, lost review evidence and extra rereads.

### What would change the recommendation

Do not shorten source by default. [Source minification](https://arxiv.org/html/2606.01326v1) reduced average input by 42% at a 12-point resolution loss in a different agent. [Observation masking](https://arxiv.org/html/2508.21433v2) worked in long SWE-agent trajectories. A [cache-aware comparison](https://arxiv.org/html/2611.22238v1) found that removing history could increase discounted cost and that shared cache warming biased comparisons. Neither result establishes a gain for short CodeBox repairs. [OpenAI caching guidance](https://developers.openai.com/api/docs/guides/prompt-caching) supports tracking cache separately. Do not count a cache hit as a raw token removed.

Follow [the fixed-look rule](#7-decide-what-advances-without-fitting-the-panel). Select opportunities from information available before acting. Include non-triggering tasks. Keep all versions, forks, follow-ups and related bugs from a repository family in one split. Reserve untouched repositories and independent graders for one locked finalist. Include easy work, builds, numeric boundaries, callbacks, cancellation, stale files and multi-turn edits. Use the named historical examples for regression checks only. A passing public example missed 22 of 26 wrong revised submissions. Resolve the [lifetime grading gap](../results/2026-12-17-required-edit.md) before counting that protection.

Compare one change at a time with the identical current control and an unchanged repeat. Randomize order, account for cache carryover and keep model effort, permissions, tools, deadlines and budgets fixed. Charge every attempt and retry. Require fewer raw tokens overall and per independent pass, preserved answered delivery and accuracy, no lost mandatory edits, protected regressions, latency or cost violations. Report wrong, missing, held, invalid and timed-out attempts. Predeclare preservation margins, sample size and spend before scoring. Use uncertainty over independent families. An unresolved bound leaves the incumbent in place. Do not pool local and Luna results or reopen stopped studies.

## Live Luna follow-up

December 17, 2026. See the [live comparison](../results/2026-12-17-luna-prefix.md) and [machine record](../results/2026-12-17-luna-prefix.json). The historical commentary association did not establish causation. The successful scoped change reduced the fixed CLI input after a clean first edit. Both arms made 27 calls, with no grade changes and 14.9% lower total tokens on 12 pairs. Applying the same change during drafting lost previously passing repairs. Unrestricted follow-ups included an invalid attempt. Keep [compact review](luna-production.md#optional-compact-review) off by default. Resolve answer overclaims and verify independent transfer, cost, timing, permissions and retention before considering adoption.

## Lean review result

The [live comparison](../results/2026-12-17-lean-review.md) and [usage record](../results/2026-12-17-lean-review.json) compare lean with review, not the original control. Eight of twelve tasks triggered. Both arms passed eight, with no grade differences. Usage fell 3.27% and the median rose from 27.218 to 27.367 seconds. Preserve the timing hold and baseline. Reopen only on independent retention, lower usage, verified answers and satisfied latency requirements.

## Local repair recovery and verification

December 17, 2026. Applies to new development runs of local_delivery.py. The earlier controller and grades in the [overnight review](decisions.md#earlier-decisions-and-other-study-scopes) remain frozen. Never reuse an earlier launch directory.

**Worker.** On the local required-edit profile, restrict the reasoning ceiling to zero for a mandatory read whose path the isolated worker already supplies. Keep 804 tokens reserved for an ordinary edit. Rig 0.47.2 exposes incomplete calls in rig-core/src/completion/request.rs at lines 468 to 473. Only an unfinished edit or write ending for length in the initial repair phase can request one action-only recovery. Rig discards incomplete arguments. The worker uses successful siblings already on disk, retains the read, permission and scope checks, and keeps the original check and answer deadlines. With less than the existing minimum call allowance, no recovery is offered. An allowed recovery still needs a real source diff. A recovered write can fail verification.

After an ordinary initial example succeeds, the worker provides current bounded source and the recorded check. It offers an answer or an edit of the same targets under the initial working clock. A changed repair is checked again. A passed example after a correction proceeds to reporting. The worker cannot read the independent grader. Direct interactive turns have no controller-defined target list or automatic public check.

**Grader.** The evaluator applies the existing 60-second public shell allowance separately to each compiled example and hidden test, in disposable copies only. Compilation, container startup and the outer 120-second guard remain separate. Both grades must reach the same executable timeout for a failed submission with timeout.json. Treat disagreement, outer timeouts, malformed scripts and infrastructure errors as incomplete. A repeatable program timeout is a failure at this budget. It does not establish an infinite loop in every case.

**Reading results.** Audit functional grades and verified deliveries separately. Additional loader or canvas evidence can withhold delivery without replacing an original pass. An unparseable handoff or incompatible instrument does not establish correctness. The two singleton canvas runs check all eight nonzero combinations of two signed offsets and zero on each axis. Neither these checks nor the loader checks prove general correctness. Report matched pass swaps, repeat variation, abandoned edits, review flags and unresolved checks. Confirm the answer text against the trace before claiming precise reporting. A diagnostic result never changes the release or search decision.
