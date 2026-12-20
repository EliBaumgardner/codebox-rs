# Judging a candidate inside its reach

December 18, 2026, `reach-evaluation-20261218`. Offline tooling and simulation only. Live search stays held. [Results and limits](../results/2026-12-18-reach.md).

## Fresh parent comparison in development

See [objective evaluation](objectives.md#fresh-parent-comparison) for the paired comparison lock, required parent and child replays, cost reconciliation and the shadow hold. Historical stored comparisons retain their own rules.

## Why

A fresh whole repair costs about 47,000 tokens and gives one pass or fail. In the 286 stored unchanged Luna runs the first reply fixed the final code in about seven of ten runs, and the first request was byte-identical across all six attempts of every task. A rerun therefore mostly re-rolls a reply the candidate did not influence. This procedure measures a candidate only where its build sends the model something different.

## Terms

- **Request digest.** The hash the runner stores for every model call: the prompt, the schema and the current workspace files (`luna/cli_study.py`, `campaign.fingerprint`).
- **Bank.** The stored unchanged runs: each reply, its digest, its tokens and the final grade.
- **Situation.** What a reply left behind, read only from what the harness observed: `no_tool_call`, `tools_no_edit`, `edit_unchecked`, `edit_public_fail`, `edit_public_pass_finding`, `edit_public_pass_clean`.
- **Reach.** The stored runs in which the candidate build sends a request whose digest differs from the stored one, and the call where that first happens.

## Steps

All commands run on the evaluator against the frozen code copy that produced the inventory, so the digest is computed the same way:

```sh
export PYTHONPATH=/home/evaluator/runs/luna-cli2.9feElPeC
cd /home/evaluator/runs/luna-cli2.9feElPeC
python3 -B $OUT/reach.py bank inventory $OUT/bank.json
python3 -B $OUT/reach.py replay inventory $OUT/h0
python3 -B $OUT/reach.py replay inventory $OUT/NAME --mount PROFILE.toml:/worker/profile.toml --rig-arg=--turn-profile --rig-arg=/worker/profile.toml
python3 -B $OUT/reach.py replay inventory $OUT/NAME --binary /path/to/candidate/rig
python3 -B $OUT/reach.py screen $OUT/bank.json $OUT/NAME/replay.json $OUT/NAME/screen.json
python3 -B $OUT/reach_cost.py $OUT/bank.json $OUT/cost.json
```

1. **Bank** (no container, no model). Labels every stored reply with its situation.
2. **Replay the unchanged harness first** (containers, no model). Every run must come back identical. If one does not, the harness or the worker image is not reproducible and no reach can be trusted until that is fixed.
3. **Replay the candidate** (containers, no model). The stored replies are fed to the candidate build inside the normal worker. The run stops at the first request whose digest differs. Tool calls, compiles and the public check run for real.
4. **Screen** (no model). Reports the reach by situation, the stored failures inside it (the most the candidate can gain), the stored passes inside it (the most it can lose) and the tokens one live continuation per reached run would need. A candidate whose reach holds fewer failures than the smallest gain worth inheriting is rejected here.
5. **Live continuation** (`continue`, uses the model). Not yet run. The prefix is replayed from the record, the differing request and every later one go to the model, and the result is graded by the unchanged controller. `--max-tokens` is a hard ceiling for the sweep. `--force-at K` sends call K live even when it matches: with the unchanged harness this is the control that measures how much the same state varies on its own.
6. **Decision.** Count wins (stored failure, child passes) and losses (stored pass, child fails) among reached runs. Accept when wins minus losses reaches the predeclared net gain and the one-sided sign test on changed runs is at most 0.05. Runs outside the reach are identical by construction and are not rerun.

The live step is driven from the Mac through the stored `luna/cli_host.py`, exactly like a Luna study: the host starts the SSH command and answers the requests it prints. `reach_selftest.py` checks that path with a scripted host and no model.

## What a candidate can be

- A turn-profile TOML (`--turn-profile`): named guardrails on or off and the other keys the build accepts. No rebuild.
- Another harness executable (`--binary`).

A candidate that changes the first request (the system prompt, the tool catalog) reaches every run at call 0. This procedure saves nothing for it; it needs whole runs.

## Limits

- Stored replies are samples from the model as it was when the bank was recorded. Re-ask a few stored first requests before relying on an old bank and compare the situations they produce.
- A continuation that follows a changed request is never taken from the record. [The Replay Gap](https://arxiv.org/html/2608.08239) shows why: after a change, 92 to 97% of logged later states never occur.
- The situation labels are descriptive. They never trigger anything inside a run.
- The reach is computed by comparing digests. No model decides which step caused a failure; [automated failure attribution](https://arxiv.org/abs/2505.00212) named the right step 14.2% of the time.
- The bank's 48 families have been seen by developers. Accepted rules still need a whole-run check on new families before any release claim.

## Research basis

- [Deng and Hu, trigger analysis](https://exp-platform.com/Documents/wsdm2015-dilution.pdf): analysing only units a change can affect cut variance 96 to 98% at 5% coverage and 79 to 85% at 33%. Valid only when the change has no effect outside the triggered set, which the digest comparison establishes here.
- [On Randomness in Agentic Evals](https://arxiv.org/html/2602.07150v2): repeated runs of one task diverge within the first 1% of tokens.
- [Chronicle](https://arxiv.org/abs/2609.20625) and [Inspect caching](https://inspect.aisi.org.uk/caching.html): replaying recorded model calls through changed code, and keying stored replies to an explicit model version.
- [Harness-Delta Attribution](https://arxiv.org/html/2610.22466v1): in score-driven harness evolution, 54% of the average gain was overfitting.

**Scope of the saving.** This procedure reduces how many repairs or continuations a decision needs. It does not reduce the tokens in one model call. On the Codex routes 78% of them are a fixed block the Codex CLI adds; the Claude CLI adds about 1,450 characters and the API routes none ([per route](../results/2026-12-19-reach-cost.md#3-and-4-caching-and-fixed-input-per-provider-route)) ([measurement](../results/2026-12-18-reach.md#addendum-same-day-what-one-test-repair-is-made-of)). Changing that block invalidates the bank; rebuild it first.

## The whole promotion decision

Owner correction, December 18: the subject is the token cost of the whole promotion decision. One 72-family comparison in the current system is 840 test repairs ([cost study](../results/2026-12-18-effort.md)): 273 by the candidate and 567 that run the parent, H0 and a fourth version again. This sequence replaces all of it. `$R` is `reach.py`, `$PARENT` the parent's record.

1. Once per parent, write its record with closing reports answered without the model. No model.
   `python3 -B $R replay $STORED $SWEEP0 --free-close --record` then `python3 -B $R inherit $STORED $SWEEP0 $PARENT` and `python3 -B $R bank $PARENT $BANK`.
2. Replay the candidate against it. No model. Runs that end without a new model call are graded here.
   `python3 -B $R replay $PARENT $SWEEP --free-close --record <candidate flags>` then `python3 -B $R screen $BANK $SWEEP/replay.json $SWEEP/screen.json`.
   To see what the candidate's harness did differently, replay the parent once with `--keep-requests` (`$PARENT_REQ`), add `--keep-requests` to the candidate's replay, and run `python3 -B $R difference $PARENT_REQ $SWEEP $SWEEP/difference.json`. It names the first piece of the request that changed (a tool result, a gate message, the instructions), which markers appeared or vanished, and how many of those runs settled without the model. Keep its per-run lines on the evaluator; they quote task text.
3. If every reached run settled, decide now at zero tokens: `python3 -B $R decide $BANK $SWEEP/replay.json $OUT`.
4. Otherwise continue the unsettled runs on the model, with a ceiling: `python3 -B $R continue $PARENT $LIVE --free-close --pass-repeats 2 --max-tokens N <candidate flags>`, then `decide $BANK $LIVE/continue.json $OUT`.
5. On `advance`, write the new parent's record: `python3 -B $R inherit $PARENT $LIVE $NEXT`. The next candidate starts at step 2 against `$NEXT`.

| Part of the current decision (`parent_policy.decide`) | Here | Status |
|---|---|---|
| Re-running the parent and H0 (567 repairs) | The stored record; `inherit` writes a later parent's | Replay verified on H0 and on an inherited record. No live promotion yet |
| The candidate's 273 repairs | Continuations of the reached runs; closing reports cost nothing | Zero-token parts measured; live continuation untested on the model |
| Weakest-area recheck | `decide`: hold when an area loses two runs net | Checked on made-up sweeps and in simulation |
| Protected success | `decide`: hold on a loss in a family the parent always passed | Same |
| No increase in tokens per verified repair | `decide --marginal-price 2`: an added pass may cost two of the parent's passes. `--marginal-price 0` restores the old rule | Same. The old rule rejected nearly every simulated fix |
| Significance level divided by lanes and rounds | `decide --decisions N` | Same |
| Validation and transfer on new tasks | Whole runs, outside this tool | Charged in the simulation as one check per five acceptances; an assumption |

The unchanged-harness control (`continue --force-at 1 --free-close`, no candidate flags, driven from the Mac by the stored `luna/cli_host.py`) was run on December 18 on 30 saved runs, 1,422,945 tokens ([result](../results/2026-12-18-reach.md#live-control-on-luna)). After a flagged design rule the grade held in 18 of 18 runs. After a failed public check 3 of 8 stored passes failed. Treat a loss as harm where the parent's result is fixed (no edit saved, clean edit) or measured stable (flagged design rule). A candidate that acts after a failed public check needs the parent continued from the same states alongside it. Keep `--area-loss 2` and `--protected-losses 0`.

`python3 -B reach_selftest.py decide $R $TMP` checks the rule on seven made-up sweeps.

## First generation, December 19

`reach-generation-20261219`, corrected by `reach-generation-void-20261219`. [Result](../results/2026-12-19-generation.md). **Void as a test.** Luna returned an empty edit, then an edit that is dead code; the run should have stopped at the first. Step 4 (live continuation of a candidate) is still untested.

Before another generation, check each of these and stop if one fails:

- **The record is the route you mean to test.** `rec-free` and `luna-cli2.9feElPeC` were recorded with the December 16 test adapter. 34 of the 80 failed runs saved no edit; the state-aware adapter, the Luna test default since December 17, has none in its 144 stored runs.
- **The proposer can see what it edits.** `rrsi/propose.py` sends one source window and nothing else. A change that needs a type or function outside the window is a guess.
- **The change does something.** Replay it before accepting it. A replay with every run identical means the change has no effect; that is a failed proposal, not a held candidate.
- **The change can clear the bar.** The situation it acts in must hold at least as many stored failures as the net gain needed.
- **A step that returns nothing is broken.** Find the cause before the next step.

What the run needed beyond the steps above:

- **Parent source.** The stored record matches the frozen December 17 root (`/home/codebox/scratch/round.I7z7hwVq/current`, source `d3a7f65f`). Build candidates from that root. Today's PC source changes the first request in all 286 runs; a parent on today's source needs a new record first.
- **Proposal.** `rrsi/propose.py` with the five situation counts of `bank-free.json` as evidence, run through `luna/cli_host.py` in proposal mode ([script](../results/generation-20261219/propose_run.py)). List the evidence ids in the schema, or the id comes back inside a sentence. An empty edit ends the round, as in `rrsi/controller.py`.
- **Build.** `rrsi/build.compile_source` in a new empty cache ([script](../results/generation-20261219/gen_build.py)). Build the unchanged root first and require the stored binary `4d1db0e2`. A cache compiled from another source keeps stale crates and fails unrelated tests.
- **Decision.** A replay with 286 identical runs means the change has no effect. Treat it as a failed proposal and do not log it as a held candidate.

What would change the decision: a change whose replay alters requests in runs that hold at least 6 stored failures goes to step 4 with a token ceiling read from `screen`.

## Proposals as situation rules, December 19

`rule-proposer-20261219`. [Result](../results/2026-12-19-rule-proposer.md). The proposer writes one situation rule, not Rust. State of the checks above:

- **The record is the route you mean to test.** Still open: the stored record is the December 16 adapter's.
- **The proposer can see what it edits.** Closed: a rule is a situation name and one line of text; `rrsi/rules.py` refuses an unusable answer and `rule_generation.py` returns the reason to the model, up to three calls.
- **The change does something.** Replay the rule before anything else. A rule's reach is the runs that entered its situation with a later request; the replay must reach those runs. A rule that reaches none is a harness fault, not a proposal result: stop.
- **The change can clear the bar.** `rrsi/rules.py` refuses a situation whose reach holds fewer stored failures than the net gain needed. Chance losses are not yet subtracted: after a failed public check the unchanged harness lost 3 of 8 passes.

How to run one:

1. **Parent.** For the December 16 record, the frozen December 17 root plus the situation-rule support only (`results/rule-proposer-20261219/situation-rules-on-frozen-root.patch` and `kernel_situation.rs`), built with `rrsi/build.compile_source` in a new cache. Gate: replayed with no rule, 286 of 286 runs identical (binary `e86a9466`).
2. **Evidence.** `rrsi.rules.evidence(bank["runs"], measured)`, with `measured` from the same-state control.
3. **Proposal.** `rule_generation.py propose OUT --facts ... --need 6 --history ... --blocked ...` on the Mac.
4. **Screen.** `reach.py replay` with `--rig-arg=--turn-profile --rig-arg=/worker/profile.toml --mount OUT/profile.toml:/worker/profile.toml`, then `screen`. The screen's live token figure is the ceiling to ask the owner for.

## Testing a rule for fewer tokens, December 19

`reach-cost-20261219`. [Result](../results/2026-12-19-reach-cost.md).

- **Price before proposing.** `rule_generation.py facts BANK OUT --need 6 [--control ...]` writes each situation's evidence with `live_tokens_to_test`: the cost of continuing every reached run and of the cheapest valid test (every stored failure and protected pass, plus the fewest other passes that could still accept). `propose --ceiling N` shows these prices to the proposer and refuses a rule above N or in a situation that cannot accept.
- **Step 4 runs staged.** Use `continue --sequential` with `--pass-repeats 1`. It runs stored failures and protected passes first and stops as soon as no remaining outcome can change the decision. Add `--sample-passes` to run only the fewest other passes for which the rule could still advance. The losses among the unrun passes are then bounded exactly (hypergeometric, alpha/2) and the sign test is run at alpha/2. Any break among the sampled passes sends every remaining pass to be run. A hold is always exact.
  - Clean-pass situation, simulated: a rule with no effect costs about 0.72M tokens instead of 4.54M; a useful rule costs 3.41M instead of 4.81M.
  - `--early-accept` now advances only once every reached pass has settled.
  - Keep `--sample-protected` off unless the owner chooses it: it samples protected passes too and weakens the zero-loss guard.
- **Hidden one-area loss.** In the clean-pass situation the fixed rule itself accepts a rule that costs one area 5 points 17 to 23% of the time, and sampling adds about 2.5 points. A cheaper test is judged against the fixed rule on the same case.
- **No narrower clean-pass situation yet.** No zero-token fact separates its 43 stored failures. Each failing family fails the same stated requirement, one the public example never tests. The next candidate fact is a requirement reader, which costs model tokens. Measure it against the stored failures before a rule uses it; the bar is in the result.

## Current Luna record, December 19

[Run record](../results/2026-12-19-rrsi-luna.md). The installed Mac operator and matching PC controller
are in [the installation guide](luna-production.md). The evaluator directory is
`/home/evaluator/runs/luna-bench.3hmWYLTR`. Use `stable-parent` with `bank.json` only after
checking the executable, controller, CLI identity, job inputs and unchanged replay. The original
`parent` contains the live receipts. Its binary is recorded separately. No old panel grades were imported.

- For a new root only, `luna_reach.py freeze PANEL BINARY SNAPSHOT OUT` reads the Mac recheck
  identity on stdin and verifies the build pair, image and exposed panel. Feed `record OUT LOCK LIMIT`
  through the matching Mac `luna.cli_host` with `CODEBOX_LUNA_REPAIR_PROFILE=recheck`. Each invocation
  reserves only unused slots, and each slot uses one family. Review interrupted reservations before resuming.
- Reconcile every provider call, including first-step clarifications. An automated closing answer costs
  zero tokens. Check the actual changed files, public check, two grades, native handoff and loader check.
  Require every stored call to replay, with matching files and handoff. A changed binary must be identified
  separately and pass this entire check. Do not overwrite the plan that recorded the calls.
- Ask for one situation rule with the current bank, rejection history, project name exclusions and
  the remaining test ceiling. Keep `luna/link.toml` in both arms. Append only the validated line in the child.
  Compare each differing request with the parent, including the work order after host formatting.
  A guardrail message changing order is a real difference. Stop and repair it before inference.
- For the single 48-family look, a two-point net gain rounds to one. The one-sided exact sign test
  at 0.05 requires at least five wins with zero losses. Every parent pass is protected because each
  family has one attempt. There is no pool of unprotected passes to sample. Use `--sequential`,
  one continuation per pass, and `--pair-parent 1` after a failed public check. Retain area, protection
  and marginal price checks. The fixed decision uses the stored outcomes. Examine same-state retries
  separately for evidence a gain could come from retrying alone. Keep this diagnostic separate from
  qualification and signed release.
- Reconcile both sides and proposal spend. Run `decide --lineage`, `calibrate` on the pairs and
  `redecide`. A worker error or incomplete charge invalidates a comparison. Preserve unstarted cases
  as unmeasured when the best possible remaining sign test fails. Do not infer a full-panel child score.
