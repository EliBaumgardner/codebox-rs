# First measurement on the unchanged PC

**Paused December 16.** See the [Luna Low proposal](luna-baseline.md) for the next baseline. The procedure here is specific to the local model.

See [the first results](component-results.md). The owner asked to fix observed harness failures before adding problems. Use the frozen requests to verify specific fixes. A rerun with a changed binary or image is a separate measurement.

For each task and arm show `passed_edits`, `failed_edits`, `missing_edits`, `invalid_attempts`, `submitted_accuracy` and `submission_rate`. Divide passed edits by passed plus failed edits for correctness. Use null when that denominator is zero. Count all attempts for end-to-end success, time and cost. Record the final response outcome separately from the grade. Existing `fail` rows with an empty edit list mean missing edits in the original development studies. Retain the raw records.

Read the [research and selection rationale](fresh-repairs.md). Start with fresh repairs from [real C++ systems](engineering-work.md). Choose by engineering demand before opening scores. Preserve meaningful surrounding code, a clear behavioral contract and a way to check it independently. Use the [earlier comparison](transfer.md) to understand difficulty. Exclude its tasks.

For each repair, identify a plausible incomplete fix and an overlooked execution path. Require the isolated grader to reject the starting state and faulty fix and accept the reference and a valid alternative. Make any dependency substitutes explicit.

For a paired comparison run the unchanged incumbent and identical copy with ordinary routing, no candidate profile and the local model's highest reasoning level, `xhigh`. Use the PC's `plan_calibration.py` and [local accuracy settings](../../docs/EVALUATION_METHODOLOGY.md#offline-campaigns). Freeze the run inputs. Start with one attempt per task on the fixed build. Use the paired planner only after checking delivery, cost and the value of repeats. Keep repeated diagnostics separate from the first pass. No retries. Preserve invalid evidence.

Report both scores, disagreements, costs and specific failure causes. Separate missing edits, broken execution and incorrect code. Check whether distinct families yield recurring recoverable errors alongside reliable successes. Confirm on fresh families. A small diagnostic cannot establish sensitivity or authorize search.
