# Local multi-generation loop

**Stopped December 18 at 13:10 (`local-multigen-stopped-20261218`).** The owner stopped the run on generation 6: it was not producing meaningful or valid results. All five evaluated generations were rejected, the +2 rule sat inside the noise of one attempt on 18 tasks, and the proposer repeated one mechanism five times. Do not resume it. The H0 attempts in the run folder remain usable as a per-task baseline for this binary, model and grader.

What other loops do (read 2026-12-18): RRSI compares each candidate with the stored incumbent score and a threshold of two standard deviations of null changes, not with a fresh re-run. DGM compares with the initial agent's score minus a 0.1 allowance and keeps every child. SICA keeps every child and picks the parent with a 95% interval. HGM samples parents by a Beta posterior over each subtree's results. GEPA accepts when the child's sum beats the parent's on a small minibatch. None of them keeps a memory of rejected ideas or removes duplicates; RRSI shows its history file to the proposer, and the evaluator-optimizer pattern in Anthropic's cookbook keeps earlier attempts in context. Anthropic's agent-evals guidance adds that a 0% pass rate over many trials usually means a broken task: check the four evolve tasks H0 failed on all six runs before any further design.

December 18, 2026. Decision `local-multigen-live-20261218`. The owner asked for an unattended development run in which the local coder improves its own harness across generations. Development only. Nothing is installed or promoted, and the signed release, production defaults and the RRSI live hold for the Luna route are unchanged.

## Where it runs

- Run folder on the evaluator: `/home/evaluator/runs/local-gen.wpXjiGUE`. The controller is `controller/local_gen.py`, a copy of this checkout's `eval-train/` plus [local_gen.py](../local_gen.py). The H0 source is `src-h0/`, copied from `~/src/codebox-rs` at 9951f1e with working changes (diff sha256 4393...419e, recorded in `source.txt`).
- Progress: `sudo -nHu evaluator cat /home/evaluator/runs/local-gen.wpXjiGUE/summary.txt` (as `eli`). The generation record is `lineage.json`, and each attempt's receipts are in `blocks/<block>/<task>.<arm>/`. Each generation's proposal, prompt, build log and binary are in `gens/gNN/`.
- Stop: `sudo -nHu evaluator touch /home/evaluator/runs/local-gen.wpXjiGUE/STOP`. The loop stops before its next reservation. Resume: remove STOP, then run `setsid nohup ./run.sh &` in the run folder. Finished attempts are replayed and never re-sent. The run does not restart by itself after a reboot.
- While it runs it holds `~/runs/desktop.lock`, so other evaluator studies on the local model cannot start. It shares the single-slot model server with any other client.

## What a generation does

1. **Proposal.** The local coder (Qwen3.8-27B IQ3_XXS, alias `coder`, 16K context) gets the H0 prompt, the parent prompt, the outcomes of the last eight generations and up to eight failure summaries from the parent's latest evolve attempts. A summary gives the area, the kind of failure, a 300-character excerpt of the public task statement and the agent's tool sequence. Hidden tests and held-out tasks are never shown. The coder returns a hypothesis, a prediction, a falsifier and one full rewrite of `KERNEL_WORKSPACE_PROMPT`. The rewrite is rejected if it is unchanged, longer than 2,400 characters, non-ASCII, drops a tool name, or names a task id, an editable file or an identifier from a task statement. Two tries per generation.
2. **Build.** The H0 source with only that constant replaced is built offline in release mode (about 30 s incremental). A test showed the system message grows by exactly the added bytes (1358 to 1452 for a 94-byte addition), so the change reaches the model.
3. **Evolve comparison.** Parent and child each make one attempt on 18 evolve tasks (3 per area), in seeded random order, with the `edit-reserve.toml` profile, xhigh effort, 240 s per attempt, no retries, and the verified local grader.
4. **Rule (fixed before any outcome).** The child becomes the parent when, on tasks where both attempts graded, it passes at least 2 more, has no more missing edits, and uses at most 1.25 times the tokens. The rule is deliberately lenient. The point of the run is to see what such selection keeps.
5. **Held-out measurement.** Before generation 1, H0 runs twice on 18 held-out tasks, which measures identical-control noise. After every third generation, H0 and the current parent each run once on the same held-out tasks. This series is the measurement of improvement across generations.

Holds: STOP file, 40 generations, a change of model identity, under 3 GB free, three invalid attempts in a row, four generations in a row without a buildable child.

## How to read the result

- Attempts average about 2.5 minutes, so expect about 90 minutes per generation and about 90 more per held-out check: roughly 10 to 12 generations a day.
- In the local study of December 17, identical controls disagreed on 13 of 43 pass outcomes. One held-out comparison of 18 tasks per arm therefore cannot separate a gain of a few tasks from noise. Read the held-out series as a trend over several checks, against the generation-0 H0-against-H0 gap.
- Accepted children are selected on the evolve tasks and re-measured on them every generation, so evolve-task gains overstate transfer. Only held-out gains count as improvement. All 48 tasks were exposed in earlier studies, so neither split is fresh work.

## What would change this decision

Stop early on repeated invalid grades, a model or grader change, or a parent that loses held-out passes against H0 in two consecutive checks. Any adoption of an evolved prompt needs a separate matched comparison on unexposed work, and the existing release procedure.
