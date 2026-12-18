# Luna Low using Codex CLI, December 16

**Stopped after 34 of 432 assignments.** The first twelve tasks provided evidence of delivery failures and repeated work. They yielded no graded wrong edit. We cannot estimate a baseline noise interval, general harness advantage or minimum detectable gain from this incomplete study.

| Workflow | Started | Passed edits | Incorrect edits | Missing edits | Timed out | Unrun | Observed tokens |
|---|---:|---:|---:|---:|---:|---:|---:|
| Plain Codex CLI | 11 | 11 | 0 | 0 | 0 | 133 | 686,756 |
| CodeBox A | 11 | 7 | 0 | 4 | 0 | 133 | 855,224 |
| CodeBox A2 | 12 | 8 | 0 | 2 | 2 | 132 | 2,184,350 |

The first timeout stopped dispatch. The other running job also timed out. Total elapsed time was 323.26 seconds. The ledger records at least 3,726,330 input and output tokens, counting cached input once. Both timeouts have unknown final spend. Probes are separate. Three CodeBox sessions exceeded the 200,000-token reference. The CLI study used a time limit and post-turn metering. It cannot be compared as a token-capped experiment with the API plan.

## What variation meant

Ten tasks had complete matched triples. Plain CLI passed ten, A six and A2 eight. The two unchanged builds both passed four. A alone passed two and A2 alone passed four. Every disagreement paired a pass with no edit. The two timeouts are outside these ten pairs. This is one partial block, with no repeats of plain CLI on any task. The 26 successful submissions out of 26 graded indicate a possible ceiling among delivered repairs. We did not observe the remaining 36 families.

All six missing edits were routed to chat. Five never requested a worker tool and one requested only `load_tools`. The replies reported difficulty finding the workspace tools. Together they used 347,294 tokens. Fourteen other completed chat attempts passed. Routing alone does not explain the outcome. See `crates/codebox-rig-adapter/src/kernel_session.rs:57,186-189` for tool loading and the archived `trials/*/trace.jsonl` for actual actions. A passing file can coexist with a failed handoff. The last action on `save_switch.0.A` contained malformed arguments and the turn ended in `needsYou`.

## Two unscored replays

- `duration_track.0.A2` failed the public example at step 3, then passed at steps 4 through 17. The file from step 3 failed two clean regrades. Files from steps 4 and 17 each passed twice. At least 332,923 more tokens followed the first public pass. The trace shows repeated rewrites despite green checks.
- `save_switch.0.A2` returned a native parser error for `patch.hpp` at step 28 while `sh check.sh` passed. The exact two files in that step passed two clean full regrades. Check the declaration and parser in isolation before changing any gate. This observation cannot establish that the warning caused every later call.

The [study controller](../luna/cli_study.py) preserves both timeouts. Replays received no score. In the evaluator account see `~/runs/luna-cli.IfvOKg2X/unscored-replay`. To reconstruct the replays, use the complete `write_file` contents from the listed trace records after confirming the matching observation says the file was replaced. Apply only those files to a fresh copy of the task workspace and run the pinned isolated grader twice.

## Next decision

Do not extend this partial panel. Diagnose the tool handoff and repeated actions on these same requests, under a new diagnostic ID. Inspect the actual worker catalog and the rendered prompt when the agent sees the original source again after an edit. Check the stopping behavior after successful public tests without assuming they prove correctness. For the next sample require fresh, independently graded mistakes in multiple families alongside repeatable successes. Increase cross-component decisions and preserve genuine callers. Keep the production calibration rule unchanged and automated search off.

## Reproduction

The frozen evaluator snapshot is `~/runs/luna-cli.IfvOKg2X`. Its CLI plan digest is `0a62272a2fa04c8f3d3e22c44677f860f1b0c5d0a50b2d90caaaad6d2adf41d6`. Run `python3 -m luna.cli_study audit study` and `python3 review_luna_cli.py study review.json` in that snapshot. The [audit](../review_luna_cli.py) uses completed slots for descriptive comparisons. The controller ledger retains every planned slot. See [CLI execution](luna-execution.md) for provider and cost limitations.
