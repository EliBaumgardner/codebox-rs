# The declaration-groups check has not been seen opening a line in a live turn, and no profile switches it on

- **Status:** Open. Built and tested with a scripted model. Run with a real one on 2026-12-09, two turns: in both the bundled model was unsure of the one pair in doubt and asked the agent, which opened the line; the harness opening a line itself has not happened in a live turn.
- **Priority:** P2. The check changes a file after the model's edit and adds text to the tool's result, and neither has been seen in a real turn.
- **Confidence:** Verified for what is built (tests below); the open points are unmeasured, not suspected faults.
- **Found:** 2026-12-08, at `777f4a4` plus the change that added the check.

## What happens

`crates/codebox-cxx/src/layout.rs` finds runs of same-type declarations, scores each neighbouring pair with the bundled model, and opens a blank line where the score clears `cut_floor`. `note_changes` in `crates/codebox-rig-adapter/src/kernel_guardrails.rs` applies it to the runs a turn wrote when the turn's profile lists `declaration_groups` (`GUARD_DECLARATION_GROUPS` in `crates/codebox-runtime/src/profile.rs`). Four things are not settled:

- **No profile lists the check.** `TurnProfile::default_guardrails` leaves it out, so it runs only for a `--turn-profile` file or a project flow that names it.
- **No live turn in which the harness opened a line.** `crates/codebox-rig-adapter/tests/kernel_layout.rs` drives that with a scripted model, and the two live turns under *Evidence* reached only the unsure note. Whether a real model's next edit still applies after the harness has re-padded the lines, and whether it reads the file again as the note tells it to, is not known.
- **`README.md` does not describe it.** The check name and the `codebox-layout` binary are in `docs/ARCHITECTURE.md` only; `README.md` held another change in progress when this was written.
- **The note about unsure pairs is unmeasured.** Pairs that score between the two floors are listed to the model with one sentence asking it to place the blank lines. On the dev pairs of divided runs 160 of 326 unsure pairs are blank lines; over all runs of four or more it is 160 of 1,107, so most listed lines need none.

## Evidence

- `eval-train/layout/runs.jsonl`, the run of 2026-12-08: floors 0.8377 and 0.2454 chosen on out-of-fold dev scores (10,224 pairs from four code bases, whole files held out). On the held-back code base's divided runs (192 pairs, 52 blank lines) the model opened 13, 12 of them where the author had one, ruled out 132 pairs of which 15 were blank lines, and left 47 unsure.
- The cut target is 0.80, the precision a blind reader reached on 60 runs of the same kind. At 0.90 no floor on the dev pairs opened more than two lines.
- The held-back code base's results were printed during dry runs before the cut target was lowered from 0.90 to 0.80. The floors come from the dev pairs only, but the test split was not scored once.
- `cargo test -p codebox-cxx --features native-cxx layout` and `cargo test -p codebox-rig-adapter --test kernel_layout` pass.

- Live turns, 2026-12-09, SequenceTree's private `tooling/benchmarks/codebox-grouping/run.py live --task families` on a scratch C++ project, `agy-cli` on `gemini-4-hydrogen-high`, built from `33d33a5`. The task writes `const int channelWidth`, `channelHeight`, `busMargin`, `busPadding` in one function.

  | Flow names | Model requests | Seconds | `[DECLARATION_GROUPS]` notes | Result | Facts the grouping tree flags or is not sure of |
  |---|---|---|---|---|---|
  | neither check | 4 | 118.8 | 0 | four declarations in one run | 1 |
  | `declaration_groups` | 4 | 122.3 | 1 | blank line above `busMargin` | 0 |
  | `declaration_groups` and `statement_grouping` | 5 | 159.6 | 1 | blank line above `busMargin` | 0 |

  In both turns with the check on, the note was the unsure one ("could not tell whether line 15 ... starts a new group"), line 15 being `busMargin`, and the agent's next edit put the blank line there. One turn per row.

## What would settle it

- A live run in a scratch C++ project with a trace, on a prompt that writes a run of six declarations, with the check on and with it off: the file on disk, the tool result the model saw, and whether its next edit applied.
- The unsure note measured as a decision value: the same task set with the note, without it, and with a cheap decision model answering the listed lines instead of the working model, compared on blank lines placed and tokens spent.
- A fresh held-back code base scored once with the shipped floors.

## Decisions for the owner

- Whether the check goes into the default checks of write turns once the live run passes, or stays something a project's flow names.
- What a wrongly opened blank line costs against a missed one. The 0.80 target stands in for that answer until it is given.
