# Where CodeBox is now

As of 2026-12-18, decision log entry 79 (`claude-cli-tool-calls-20261218`). Rewrite this file, do not append to it, in the same session as any new decision or result. `python3 scripts/results.py --check` fails until this line names the newest decision log id. Each line names the decision it rests on; `python3 -B scripts/evaluation-context.py --check` shows the full entry.

## The goal

The owner's words, 2026-12-12: "test, evaluate and improve model performance on the harness in an automated way ... evaluating and iterating the harness to improve performance without regression". The target is recursive self-improvement (RRSI): a model proposes changes to the harness, the evaluator accepts only real improvements, accepted changes are inherited by the next generation, and the final harness solves more unfamiliar C++ engineering work than the starting one (H0). Production promotion is a separate owner decision. "C++" means software engineering in existing repositories, not algorithm exercises (owner, 2026-12-16).

## Stage

The project can measure a harness change on real work, has shown that its comparison detects a real gain, and has simulated whole improvement searches. It has not yet run an automatic search on real work, and no model-proposed change has been accepted.

| Step toward RRSI | Status | Evidence |
|---|---|---|
| 1. A workload that is not saturated | Done | 48-family Luna Low panel; exercises retired for gains (`exercise-ceiling`, `luna-low-implementation`) |
| 2. Baseline and noise of the unchanged harness | Done | CodeBox 206/288, plain Codex CLI 118/144; two identical CodeBox copies exchanged 25 wins and 20 losses on 135 pairs, a 95% range of plus or minus 9.6 points between their scores (`luna-cli2-development-inventory`) |
| 3. A comparison that detects a real gain | Done | State-aware adapter 99 to 118 of 144, p = 0.0022 (`paired-state-aware-delivery`); 94 to 111 under verified scoring (`rrsi-controls-20261217`) |
| 4. A real improvement shipped | Done | Recheck adapter is the production Luna repair default (`luna-production-recheck-20261217`, operator decision, not statistical qualification) |
| 5. One model-generated change through the evaluator | Done, rejected | Generated Rust edit lost to an identical control (`rrsi-round-one-held-20261217`) |
| 6. An acceptance rule that admits good changes and stops harmful ones over many generations | Not met | Independent evaluator accepts 80 to 91% of simulated five-point gains but lets 17 to 22% of hidden one-area losses through; six multi-generation schedules missed qualification (`independent-winner-20261217`, `rrsi-multigen-hold-20261218`) |
| 7. Live automatic search with inheritance | Held | No live search, no new parent (`rrsi-multigen-hold-20261218`) |

## What runs in production

- Signed release sequence 1 (native parser fix, installed 2026-12-16, `pc-release-native-empty-default-installed`) is the verified reference a401d918.
- The live desktop launcher has drifted from it (now d221bb17). Production comparisons are held until the running build's managed identity is rechecked (`release-drift-20261218`, `desktop-recheck-20261218`).
- Luna repair tests use the installed harness with the `recheck` adapter (`luna-production-recheck-20261217`). The production operator includes the independent evaluator (`production-winner-20261217`).
- `claude-cli` passes tools as the CLI's own tool calls (`claude-cli-tool-calls-20261218`).

## What is established, with its limits

- **Measurement.** Compare per family, paired, with a planned sign randomization test (`paired-development-rule`). Count only verified delivery: an edit that was made and passes the supplementary checks (`luna-completion-audit-20261217`). Missing and wrong edits are reported separately.
- **Detection.** A known five-point gain is detected by the independent evaluator in 79.6 to 90.5% of simulations, with 3.2 to 3.4% false acceptance (`independent-winner-20261217`). These are simulations resampled from 45 historical families, not live rates.
- **Cost of a decision.** One independent decision reserves about 2,436 to 2,592 solver assignments, about 125 million modeled tokens (`results/2026-12-17-winner.md`).
- **Guarded rebuild.** Raises historical verified deliveries from 111 to 120 of 144 and passed six new components with about a quarter of the tokens; small and exposed samples (`guarded-rebuild-20261218`). Development only.
- **Local model.** The local coder track is development only. The required-edit worker delivers edits but has no clear accuracy gain (`local-night-audit-20261217`). The local multi-generation loop was stopped as invalid (`local-multigen-stopped-20261218`).

## What blocks the next step

1. **Hidden regressions.** A five-point loss in one area offset by gains elsewhere passes 17.2 to 21.9% of the time at the ordinary budget; under 2% only at four times the budget.
2. **Cost per decision.** About 2,500 assignments per independent decision.
3. **Task supply.** The qualifying simulations assume 258 primary families; the real panel has 45 complete families. Resampling them does not create independent work.
4. **No confirmed first parent.** 0 of 20,000 simulated broad gains were confirmed as a first parent under the strict replay (`parent-replay-20261217`, replayed through `rebuild-parent-replay-20261218`).
5. **Proposal quality.** How often a real proposer produces a useful change is unmeasured; the one live proposal failed.

## Open questions from the owner, not yet answered

- Compare candidates against the stored baseline instead of re-running the unchanged harness, and say how the model judges a change before it is tested (2026-12-18).
- Accept an incremental improvement to a small subsystem on evidence concentrated on that subsystem (2026-12-18).
- Unify the evaluation mechanism so improvements land in the evaluator actually used (2026-12-18).

## Not covered by this file

The conversations from 2026-11-18 to 2026-12-14 are summarized in [history](history.md) from a partial reading; run `python3 scripts/research-coverage.py status <session-id>` for what a session has read.
