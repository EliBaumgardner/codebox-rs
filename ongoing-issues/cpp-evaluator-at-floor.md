# C++ evaluation has repeatable successes but needs fresh calibration

- **Status** Open. Keep the incumbent and leave automated search off.
- **Priority** P1. A single-file build accepted invalid header changes. Two desktop coding episodes exceeded the token budget.
- **Confidence** Verified on public diagnostics. Performance on unseen work remains unknown.
- **Found** 2026-12-12, working tree based on `968bb4a`. The compared binaries include the same uncommitted changes. The candidate enabled the navigation experiment directly. The final code makes that behavior opt-in.

## December 13 PC calibration

The [PC evaluation record](../eval-train/results/2026-12-13-panel01.md) covers the 99 attempts and the repository replays. The header diagnostic candidate passed 23/33 against 12/33 for the incumbent and 13/33 for its identical control. Three context overflows and four over-budget attempts left calibration incomplete. Keep search off.

## What happens

The goal is higher functional C++ success without losing any existing task or increasing total tokens. A useful comparison needs correct edits, edge cases, real build and repository behavior, stable retained solutions, multi-turn checks, paired provider usage and an independent evaluator. A smaller tool response alone does not meet those requirements.

## Incumbent measurements on December 12

The [baseline report](../eval-train/artifacts/baseline-20261212/summary.md) and its adjacent protocols, fixture snapshots and trial records are local evaluation artifacts. See the [playbook](../eval-train/EVALUATION_PLAYBOOK.md) for how to repeat the investigation. The model served by the desktop ran with longer deadlines and a larger generation allowance than the two local models. The solver and grader stayed in separate Linux containers on the Mac. Compare results within each panel.

**Current ordinary-routing baseline.** A fresh run with the revised checks passed 9/12 attempts using 184,712 provider tokens, or 20,524 per verified success including failed attempts. Ticket issuance and version each passed 3/3. Sign passed 2/3, with one chat-routed attempt that made no edit. Clamp passed 1/3, with two duplicate-definition link failures. Only version was both protected and stable. The same model, solver, prompt and budget produced a different result from replaying the first batch. No candidate or optimization was involved. See `corrected/ordinary/baseline.json` for the measurements.

On the original checks, the desktop passed 12 of 12 ordinary attempts across four tasks using 224,087 provider tokens. Fixed code mode passed 20 of 27 across nine tasks using 669,663 tokens, including two trials over the 64,000-token episode cap. These panels overlap. They cannot be combined to estimate general C++ performance.

The saved headers exposed a grading error. Every fixed-code clamp and peak submission dropped `inline` and failed to link in a two-file program. The reference peak implementation also returned infinity on mixed finite and nonfinite inputs. Added a second source file for header checks, verified the shared version constant and corrected the peak reference and tests. The original scores and retention indexes remain tied to the original hashes. The retrospective replay is a diagnostic and cannot authorize search.

- Replaying the same submissions gave 10/12 on ordinary routing, 14/27 in code mode and 3/3 on the two-turn counter. In code mode only version, sign, tickets and layers passed all three attempts. Version was the sole stable protected case. Clamp and overlap each passed zero of three. The two-turn panel used 72,686 tokens.
- The local 1.7B replay passed 1/12 ordinary attempts. The 4B Instruct replay passed 2/12 ordinary, 2/27 fixed-code and 2/3 two-turn attempts. The first two 4B panels have incomplete usage. Six ordinary attempts encountered a provider tool-schema error. A disk-space interruption on the coding panel kept its original reservation.
- Across all panels, 12 original passes failed the revised checks. Ten had duplicate external definitions and two also lacked include guards. In `diagnostic.csv`, restoring inline linkage and include protection made all 12 pass. Returning zero in the repaired bodies failed all 12 by assertion. The eight synthetic ranker controls passed. These checks establish sensitivity to these specific faults. They do not measure the benefit of changing the model or harness.
- With this fixed-code replay, only three of six development families have room for a quality gain. Even three wins with no losses give a one-sided sign probability of 1/8. The 0.05 screen needs at least five independent wins with no losses. Extend the public workload using separately sampled real C++ projects before spending a full calibration budget. Keep the stable cases and preserve the existing threshold.

## Earlier navigation comparison

The local run directory is `eval-train/artifacts/navigation-20261212/`. See `protocol.txt`, the frozen controller copies, plan hashes, reports, logs and per-attempt submissions. These are public diagnostics. No private confirmation set was opened.

- `repo.log` and `navigation-replay/{baseline,candidate}/trace.jsonl` record the navigation replay. On SequenceTree revision `d33bace` with the processor channels excised, two identical root listings and a channel-directory listing returned 51,250 + 51,250 + 86 bytes before and 88 + 34 + 86 after. Both found the same five channel files. This was scripted and has no model score.
- `cal-1.7b/report.json` covers clamp and ticket issuance. The baseline spent 16,773 provider tokens and the candidate spent 40,549. Both failed twice. The separate same-binary control also failed twice. `fixed-cpp-1.7b/report.json` covers block counting, ring buffer repair, dependency separation, overlap and peak allocation. Both failed all five, spending 55,803 and 37,647 respectively. Across those seven matched cases, 72,576 versus 78,196 tokens is a 7.7% increase. The total is descriptive. The two controller snapshots differ in timeout cleanup. These were one attempt per case, 45 seconds, 64,000 tokens per episode, 384 generated tokens per request.
- `fixed-session-1.7b/report.json` records a failed checkpoint and a candidate timeout. In `repo-model/{baseline,candidate}/result.json` the baseline timed out after at least 62,915 observed tokens. The candidate left the real repository unchanged after 13,978. The unchanged and restored Harbor controls in `../cpp-general-20261212/repo-{unchanged,reference}/` scored 0 and 1. No valid total-token comparison is possible on those timeouts.
- `cal-4b/readiness.json` records three timeouts across six attempts, including the identical control. None passed. `model4b-info.json` identifies the installed 4B model as the Thinking variant. The generation ceiling makes this a budget diagnostic. No larger-model ranking follows.
- `anchors/trials/cpp_version.0.baseline/0/trace.jsonl:1` reports `"mode":"chat"` alongside `"allow_writes":true`. Both creation prompts routed to chat. This differs from the [read-only classification issue](classifier-writes-floor-escalates-clear-edits.md). Repeating with explicit code mode led to two header submissions, neither correct. `routed/trials/cpp_version.0.probe/0/verifier.log` reports a redefinition when included twice. The identical-control version attempt exceeded the token budget. Both exploratory panels stay separate.
- The uncapped pilot was stopped after generation continued past the worker deadline. A pipe cleanup error interrupted the first 1.7B session and five-task runs. The fresh `fixed-*` runs supersede those incomplete attempts. All eight synthetic ranking checks passed. Both `block-rrsi.log` and `block-gepa.log` say `optimization blocked`. No model trained or candidate was promoted.

## What would settle it

Establish solved and unsolved development cases plus independently regraded historical successes. Compare a manual intervention with an identical-build control under a model and budget that can complete edits. Use the [calibration procedure](../docs/EVALUATION_METHODOLOGY.md#calibration-before-search) before automated search. Require independent validation, per-task retention and private confirmation for release. Keep classifier behavior and fixed code mode in separate panels.
