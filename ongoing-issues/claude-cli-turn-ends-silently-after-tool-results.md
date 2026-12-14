# A claude-cli turn sometimes ends with no reply right after its tool results

**Priority:** P2. **Status:** Open. **Confidence:** Verified one parser failure in a captured reply. Other silent turns remain unexplained. **Found:** 2026-12-12, commit `968bb4a` plus the working tree, while replaying the usage-counter failure (`feasibility-not-tested-and-substitute-passed-as-done.md`).

## What happens

A headless run with `--provider claude-cli --model sonnet` runs its tool calls, then the run ends with no text and no further call. The person gets the rig's own account (`unanswered_response`, `kernel_run.rs`): "The model ended this run without answering ... the model ended the turn without a message". The response check does not send it back, because it only judges a turn whose outcome is an answer.

## December 13 replay

The [captured edit and control](../eval-train/results/2026-12-13-panel01.md#separate-cli-parser-replay) reproduced a nonempty CLI response turning into an empty turn. The experimental parser routed that response to repair. The deployed build is unchanged.

## Evidence

Scratch project `usage_demo` (three providers, one with no usage data), the same prompts on two builds:

- Third turn of a three-turn `--session-jsonl` run ("Can it just be a label with a percent like this: "Usage: 45%""): ended silently on the build before the 2026-12-12 change (after `edit_file` x2 and `run_shell`) and on the build after it (after a `write_file` refused for not reading first). Both turns were classified `analysis`.
- A one-turn control ("Make the status line show "Usage: NN%" for claude and agy ..."): ended silently once in 5 runs on the build after the change (after four `read_file` calls), and 0 in 5 on the build before. Not enough runs to tie it to either build.

## What would settle it

1. Compare other silent turns with the captured edit and check whether the same parser path accounts for them.
2. Run the control 20 times on each build to see whether the rate differs.
3. If the model's step is empty, send it back once as an empty reply is (`EMPTY_REPLY`, `kernel_response.rs`), with a probe and a control.
