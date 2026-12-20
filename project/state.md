# Where CodeBox is now

As of 2026-12-19, decision log entry 93 (`restore-paired-evidence-20261219`). Rewrite this file, do not append to it, in the same session as any new decision or result. `python3 scripts/results.py --check` fails until this line names the newest decision log id. Each line names the decision it rests on; `python3 -B scripts/evaluation-context.py --check` shows the full entry.

## The goal

The owner's words, 2026-12-12: "test, evaluate and improve model performance on the harness in an automated way ... evaluating and iterating the harness to improve performance without regression". The target is recursive self-improvement (RRSI): a model proposes changes to the harness, the evaluator accepts only real improvements, accepted changes are inherited by the next generation, and the final harness solves more unfamiliar C++ engineering work than the starting one (H0). Production promotion is a separate owner decision. "C++" means software engineering in existing repositories, not algorithm exercises (owner, 2026-12-16).

## Stage

**Development detection is established under the tested conditions.** The [paired precision schedule](../eval-train/guide/paired-screen.md#validation-record) detected a five-point gain in 87.0% and 87.2% of simulations on 45 fixed families, with looks at 6, 12 and 30 repeats per version. Both lower interval endpoints exceeded 85%. The open problem is affordable protection against hidden losses and transfer to unfamiliar work. The [audit](../eval-train/results/2026-12-19-precision.md) retires the all-area design as a requirement. No new parent, pilot or release (`restore-paired-evidence-20261219`).

The project can measure a harness change on real work, has shown that its comparison detects a real gain, and has simulated whole improvement searches. One Luna rule has now been evaluated live with paired retries. It did not advance. No automatic multi-generation search or model-proposed parent has been approved.

| Step toward RRSI | Status | Evidence |
|---|---|---|
| 1. A workload that is not saturated | Done | 48-family Luna Low panel; exercises retired for gains (`exercise-ceiling`, `luna-low-implementation`) |
| 2. Baseline and noise of the unchanged harness | Done | CodeBox 206/288, plain Codex CLI 118/144; two identical CodeBox copies exchanged 25 wins and 20 losses on 135 pairs, a 95% range of plus or minus 9.6 points between their scores (`luna-cli2-development-inventory`) |
| 3. A comparison that detects a real gain | Done | State-aware adapter 99 to 118 of 144, p = 0.0022 (`paired-state-aware-delivery`); 94 to 111 under verified scoring (`rrsi-controls-20261217`) |
| 4. A real improvement shipped | Done | Recheck adapter is the production Luna repair default (`luna-production-recheck-20261217`, operator decision, not statistical qualification) |
| 5. One model-generated change through the evaluator | Completed, parent retained | Luna proposed diagnosing a failed public check, correcting its cause and rerunning the check. The rule fixed 0 of 2 continued failures. Unchanged retries fixed 0. Even fixing all 4 unstarted cases would leave at most 4 wins, below the five required. Keep the parent. (`luna-rule-live-20261219`) |
| 6. Reliable acceptance over many generations | Open | Independent comparison passed 90.5% and 79.6% of modeled broad gains, but also 17.2% and 21.9% of concealed five-point losses at ordinary cost. No affordable whole-search qualification (`independent-winner-20261217`, `restore-paired-evidence-20261219`). |
| 7. Live automatic search with inheritance | Held | No live search, no new parent (`rrsi-multigen-hold-20261218`) |

## What runs in production

The later staged operator `cedb5323` matched 130 files and replayed the hold and charges. Eight scripted routes passed 48 file-operation checks (`area-confirmation-20261219`). The earlier operator `4714a7ca` remains isolated. A temporary pointer rehearsal reproduced the hold and charge totals before and after rollback. The installed pair remains in place (`objective-shadow-20261219`).

- Signed release sequence 1 (native parser fix, installed 2026-12-16, `pc-release-native-empty-default-installed`) is the verified reference a401d918.
- The desktop launcher runs `ad75a900` and fails the managed release identity check. Keep the signed reference and desktop separate. No desktop comparison or swap (`luna-rule-live-20261219`).
- The [installed Luna bench](../eval-train/guide/luna-production.md) uses Mac operator `1f5c388d`, matching evaluator and the state-aware recheck profile. The isolated rule parent is `68906f94`. It includes the working-tree changes and stable feedback order. The installed offline evaluator reproduced the staged outputs. Its previous measured acceptance rates and first-parent rates are historical, with different controller and qualification identities (`luna-rule-live-20261219`).
- `claude-cli` passes tools as the CLI's own tool calls (`claude-cli-tool-calls-20261218`).
- API routes ask for the provider's prompt cache through Rig's neutral options, read references keep the earlier copy on every route, and the local route's shared tool-text limit moves in steps (`prompt-cache-20261219`). On the PC checkout and the packaged Mac client; the owner's running sessions keep the old binary until relaunched.

## What is established, with its limits

- **Measurement.** Compare per family, paired, with a planned sign randomization test (`paired-development-rule`). Count only verified delivery: an edit that was made and passes the supplementary checks (`luna-completion-audit-20261217`). Missing and wrong edits are reported separately.
- **Independent acceptance.** For one frozen five-point gain, the independent evaluator accepted 90.5% with triples and 79.6% with individual draws. Unchanged proposals passed 3.2 to 3.4% of the time (`independent-winner-20261217`). These are simulations resampled from 45 historical families, not live rates.
- **Cost of a decision.** One independent decision reserves about 2,436 to 2,592 solver assignments, about 125 million modeled tokens (`results/2026-12-17-winner.md`).
- **Guarded rebuild.** Raises historical verified deliveries from 111 to 120 of 144 and passed six new components with about a quarter of the tokens; small and exposed samples (`guarded-rebuild-20261218`). Development only.
- **Reach evaluation.** [Current Luna generation](../eval-train/results/2026-12-19-rrsi-luna.md). Luna proposed diagnosing a failed public check, correcting its cause and rerunning the check. The rule fixed 0 of 2 continued failures. Unchanged retries fixed 0. Even fixing all 4 unstarted cases would leave at most 4 wins, below the five required. Keep the parent. 1,551,624 tokens including the new parent record, proposal and both sides of live testing. 34 verified deliveries from 48 fresh parent repairs. All tasks saved edits. The corrected build replayed all 48 and the child changed only the intended six. No new parent or transfer claim. Use `stable-parent` with `bank.json` on the installed evaluator after checking identities and replay. The raw capped retry has no final handoff. Both offline grades of its recovered file failed (`luna-rule-live-20261219`).
- **Local model.** The local coder track is development only. The required-edit worker delivers edits but has no clear accuracy gain (`local-night-audit-20261217`). The local multi-generation loop was stopped as invalid (`local-multigen-stopped-20261218`).

## What blocks the next step

1. **Hidden regressions.** A five-point area loss offset by improvements elsewhere passed 17.2% and 21.9% of independent comparisons at ordinary cost, falling below 2% at four times the ceiling. The reach study also found hidden harm at 17 to 23% after a first clean pass. These are distinct from unchanged controls (`independent-winner-20261217`, `reach-cost-20261219`).
2. **Cost per decision.** This generation spent 1,321,440 parent tokens, 15,309 proposal tokens and 214,875 live test tokens. An early hold on two pairs cannot price an accepted rule. A compatible next rule can reuse the record after exact replay. Do not use a different adapter's stored calls. The CLI controls its own caching (`luna-rule-live-20261219`, `prompt-cache-20261219`).
3. **Task supply.** The precision screen used 45 fixed families. The independent comparison resampled 258 primary families from that history. Repeats improve precision within the panel. A separate transfer claim requires independent projects (`restore-paired-evidence-20261219`).
4. **No confirmed first parent.** 0 of 20,000 simulated broad gains were confirmed as a first parent under the strict replay (`parent-replay-20261217`, replayed through `rebuild-parent-replay-20261218`).
5. **Proposal quality.** Luna produced a valid rule on the first call and made additional edits on both tested cases. Neither passed. Keep the failed-check mechanism in rejection history. A rule on a different situation needs a new replay (`luna-rule-live-20261219`).
6. **Rule support.** The working tree and isolated bench support situation rules. Both arms use the same schedule and explicit post-edit and header feedback order. Stop if any unrelated request changes (`luna-rule-live-20261219`).
7. **Limits.** One exposed run per family, 40 automatic closings and two same-state pairs do not qualify automatic search or a production change. Require independent whole-run agreement and transfer on new families before a release claim. An interrupted control needs an exact evidence audit before any use (`luna-rule-live-20261219`).
8. **Input outside the harness.** Every Codex call made under the owner's account on the Mac, both the Luna evaluation host and the `codex-cli` route, includes the owner's own `~/.codex/AGENTS.md` (1,790 bytes of personal rules); `--ignore-user-config` does not drop it. Removing it needs a Codex home for evaluation that holds only the sign-in, which the owner decides (`reach-cost-20261219`, `reach-cost-correction-20261219`).

## Open questions from the owner

- How often does a distinct Luna rule improve verified delivery beyond unchanged retries? This generation did not establish an improvement.
- How much does an accepted rule cost with transfer and retention included? The current run stopped before acceptance.
- The production bench now runs the current isolated rule procedure. Desktop comparison still requires managed identity and a separately reviewed release.

## Not covered by this file

The conversations from 2026-11-18 to 2026-12-14 are summarized in [history](history.md) from a partial reading; run `python3 scripts/research-coverage.py status <session-id>` for what a session has read.
