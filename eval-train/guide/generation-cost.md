# Cutting the cost of a generation: research and implementation plan

December 19, 2026. A plan, not a decision. Nothing here has run on a model. Live search, H0 and signed sequence 1 are unchanged. It follows the [reach procedure](reach.md) and its [results](../results/2026-12-18-reach.md). It obeys the model-agnostic rule in [AGENTS.md](../../AGENTS.md#project-guidance).

## The question

The owner asked for one generation of regulated recursive self-improvement on the local model, and asked how to cut its cost in two places:

- **Across generations:** the work of judging each candidate, while keeping decisions accurate.
- **The first generation:** two one-time checks that the [reach decision](reach.md#the-whole-promotion-decision) still owes. Together they cost about 3.5 to 4 hours before the first candidate is judged.

The owner's proposal: learn the needed calibration gradually across generations instead of paying for it up front.

## What one local generation costs today (measured)

These figures come from 291 attempts of the stopped local run (`/home/evaluator/runs/local-gen.wpXjiGUE`) and the `llama-coder` server log for 10:00 to 13:10 on December 18 (92 attempts). The model was Qwen3.8-27B IQ3_XXS on llama.cpp b12556, single slot, 16K context, xhigh effort.

| Quantity | Value |
|---|---:|
| Tokens counted per attempt (input plus output) | about 57,000 |
| Generated tokens per attempt (reasoning plus reply) | about 6,300 |
| Freshly processed prompt tokens per attempt | about 7,300 |
| Model calls per attempt | 8.18 |
| Wall time per attempt | 123 s (mean), 142 s (median), 240 s cap |
| Generation speed | 56 tokens/s |
| Prompt processing speed | about 1,100 tokens/s |
| Share of model time spent generating | about 91% |

**On the local model, time is spent on generated tokens, not on input.** The server reuses the prompt prefix from its cache. A call processes only the new tail of the prompt, typically a few hundred tokens. One call in the sample generated 4,160 tokens in 84 s under a reasoning budget of 4,131. Trimming the prompt therefore saves little time here. Saving time means:

- running fewer continuations (a continuation is a stored run resumed live from a saved point),
- making fewer calls per continuation,
- generating fewer tokens per call.

On Luna the cost is different: per call, 78% of the tokens are a fixed block the Codex CLI adds, served from cache in 94% of the calls of a 12-worker study but in 1 of 9 lone calls ([per route](../results/2026-12-19-reach-cost.md#3-and-4-caching-and-fixed-input-per-provider-route)) ([measurement](../results/2026-12-18-reach.md#addendum-same-day-what-one-test-repair-is-made-of)). Each provider's cost is reported in its own units, as the model-agnostic rule requires.

The cost of an accepted improvement multiplies these factors together:

- candidates tried per acceptance,
- continuations per candidate,
- calls per continuation,
- generated tokens per call,
- plus the one-time and periodic checks.

Each phase below names the factor it acts on.

## What the research says

**Pooling noise estimates across experiments (the owner's idea) is established practice.**

- [Deng 2015](https://exp-platform.com/objective-bayesian-ab/) learned the prior for Bing's A/B tests from thousands of earlier experiments, rather than from a fixed assumption.
- [Smyth 2004 (limma)](https://gksmyth.github.io/pubs/ebayes.pdf) shrinks each test's variance toward a pooled estimate. This adds effective degrees of freedom exactly when each test has few replicates.
- [Executable Prefix Values](https://arxiv.org/abs/2610.17633) keyed every restart by (trajectory, step, seed) and never ran one twice. Its continuations accumulate per state. In its test-retest at 8 restarts per state, 21 of 30 states agreed exactly. It confirmed at 32 restarts.
- In evolutionary search:
  - [fitness inheritance](https://arxiv.org/abs/cs/0402032) gives a share of offspring scores derived from their parents instead of evaluating them.
  - [Accumulative resampling of elites](https://ore.exeter.ac.uk/repository/bitstream/10871/17039/1/EMO_2015_final_version_fieldsend.pdf) re-evaluates the surviving best rather than everyone.
- The [Huxley-Gödel Machine](https://arxiv.org/html/2510.21614v3):
  - evaluates one agent-task pair at a time,
  - pools success counts over each agent's descendants into a Beta posterior,
  - chooses what to evaluate next by Thompson sampling.
  It reached higher accuracy with 2.38 times fewer CPU hours than the Darwin Gödel Machine on SWE-bench Verified-60, and 6.86 times fewer on Polyglot.

**Most of the noise is the model re-rolling, and pairing removes much of it.**

- [Wang 2025](https://arxiv.org/html/2512.21326v2) splits evaluation noise into two parts:
  - prediction noise: the same question answered differently on another run,
  - data noise: which questions happen to be in the set.
- Prediction noise was the larger part, about twice the data noise on MATH500. Pairing plus averaging was 3 to 6 times more powerful than an unpaired test.
- Each evaluation has a characteristic total noise of about p(1-p) for a pass rate p. That figure is usable as a default before any control has run. The split between the two components moves with settings such as temperature, so it must be re-measured when those change.
- [Miller 2024](https://arxiv.org/abs/2411.00640) gives the same paired-difference result.
- The project's own data agree: 77% of outcome variance is the same task rerun (`reach-evaluation-20261218`).

**Shared random numbers make paired runs agree more.** If parent and child sample with the same random numbers, their outcomes correlate and the variance of the difference falls. This is the "common random numbers" technique, standard in simulation ranking ([BayesRS](https://arxiv.org/abs/1410.6782)). For language models it is done by reusing the sampling noise:

- [Ravfogel et al. 2025](https://arxiv.org/abs/2411.07180) and [Chatzi et al. 2024](https://arxiv.org/abs/2409.17027) build counterfactual generation on the same idea.
- [Twin probes](https://arxiv.org/abs/2612.10605) used 24.8% fewer tokens than independent probes at 1.1 points higher accuracy.

Limits:

- It needs control of the sampler. Hosted models may not offer it.
- It helps only when the paired outcomes are positively correlated.
- The variance figures in the Twin paper come from a toy example, not a measured agent workload.

**Stopping as soon as the answer is known is valid if the test allows it.**

- [Turner and Grünwald](https://ir.cwi.nl/pub/31674) built sequential A/B tests from e-values. These keep their error guarantee under optional stopping, and decisions often came earlier than with Fisher's exact test.
- In the [e-RT](https://arxiv.org/html/2512.04366v6) simulations, a test powered at 80% had about a 50% chance of stopping near halfway. It had less power than a fixed-sample test.
- [Racing](https://link.springer.com/doi/10.1007/978-3-642-02538-9_13) drops candidates once the evidence against them is enough.

**Cheap gates before expensive evaluation are universal, but they are only filters.**

- AlphaEvolve's evaluation cascade ([developer guide](https://docs.cloud.google.com/gemini/enterprise/docs/alphaevolve/developer-guide/evaluator-implementation-patterns)) runs cheap checks before full evaluation.
- The [Darwin Gödel Machine](https://arxiv.org/html/2505.22954v3) evaluates candidates in stages on growing task subsets and keeps the full benchmark for final evaluation.
- [SIFT](https://arxiv.org/abs/2609.19526) places an LLM judge in front of a 4-task gate.
  - Its judge's ranking correlated about 0.7 with benchmark accuracy.
  - A weaker judge (gpt-5 instead of gpt-5.4) picked worse final agents.
  - The judge was stronger than the coding model in every run.
  - In SIFT's TerminalBench run, the candidate with the top search score repeated at 28.1%, against 36.7% for the judge's choice.
  - On Polyglot, the search without the judge reached 29.8%, against 35.1% with it.

**Choosing which tasks to run matters.**

- [Fluid Benchmarking](https://arxiv.org/abs/2509.11106) picks items adaptively using item response theory, a model of each item's difficulty. It cut variance and used 50 times fewer items on MMLU.
- [Active testing](https://arxiv.org/abs/2103.05331) chooses informative test points and re-weights them so the estimate stays unbiased.
- A task the parent always passes or never passes carries little paired information about a small gain.

**Predicting outcomes early is not safe for close comparisons.**

- [EarlyEval](https://arxiv.org/abs/2609.02783) cut 13% to 26% of steps and kept leaderboard rank correlation at 0.96 to 0.99.
- Its scores were shifted systematically by 1 to 2 points, and it reported no paired error rates. A 1 to 2 point shift is the size of the gains this project is trying to detect.

**Restarting from saved states is the right unit, but restarts vary.**

- [Executable Prefix Values](https://arxiv.org/abs/2610.17633) predicted a 0.45 success rate for restarts and observed 0.39.
- The project's own Luna control flipped 4 of 30 restarts (`reach-control-20261218`). All 3 restarts after a failed public check that flipped went from pass to fail.

## The plan

Phases are in order of dependency. Each phase:

- is checked offline first at zero model tokens,
- then gets one live check under a token ceiling the owner approves,
- says what result would disprove it.

### Phase 0. One call record for every route (prerequisite, no model tokens)

The reach tools read Luna's records only. They import `luna/cli_study.py` for the request digest and drive the model through the Mac's `luna/cli_host.py`. The local kernel route records `trace.jsonl` and `usage.jsonl`, which hold tool calls, observations and usage, but no request digest and no reasoning text. Reach cannot run on the local model until this is fixed.

1. **Shared record.** Define one per-call record:
   - request digest (messages, tool schemas, sampling settings, workspace digest),
   - full reply (tool calls and visible text, plus reasoning text where the provider returns it),
   - usage split into fresh input, cached input, generated and reasoning tokens,
   - seed when the provider takes one,
   - latency.
   Write it from the Rust provider layer, so every route produces it. Move the digest computation out of `luna/cli_study.py` into a shared `eval-train/callrecord.py` that `reach.py` imports.
2. **Replay provider for the kernel route.** It answers each request from the record while the digests match. At the first mismatch it passes that request and every later one to the live endpoint. This is the kernel-route equivalent of `cli_host.py` and the `--force-at` option.
3. **Gate.** The unchanged local harness replays its own new records 100% identically, as Luna did on 286 of 286 runs. `reach_selftest.py` gains a kernel-route case with a scripted endpoint.
4. **Disproved if** llama.cpp replies to a byte-identical request differently between runs with the same seed, or local runs cannot be reproduced for another reason. Then a saved state cannot stand for the parent, and Phase 2 must pair every continuation.

### Phase 1. A local bank (one time per model and harness root)

The stopped run holds about 190 attempts of the unchanged harness on 36 tasks: 36 H0 and 154 runs of the parent, which never changed from H0. They lack request digests.

- First try to rebuild their requests from `trace.jsonl` and check them against the stored prompt token counts. Where all calls of a run match, the run joins the bank at zero tokens.
- Otherwise record a new bank: 36 tasks at 4 attempts each is 144 attempts, about 5 hours unattended.

The bank also gives each task's pass rate. Phase 6 needs those rates.

### Phase 2. Replace the separate control with paired parent continuations that accumulate

This is the owner's proposal, made concrete. It acts on the first-generation one-time cost.

1. **Pair in each generation.** For each run a candidate reaches, also continue the parent from the same saved state, with probability q. The parent's outcome from the same state, against the candidate's, is a paired observation. The parent's own flips are the noise measurement, taken on the states that matter for this decision.
2. **Pool by situation.** Keep a Beta posterior for each situation label (`edit_public_fail`, `edit_public_pass_finding` and so on). It holds the probability that the parent's outcome flips when continued from that state.
   - Start it from a weak prior that carries the measured rates from other models (Luna: 0 of 18, 3 of 10, 1 of 2) at two pseudo-observations.
   - Where no other model has data, start from the whole-run p(1-p) default.
   - Store it per model, as the model-agnostic rule requires.
3. **Allocate by uncertainty.**
   - q is 1 while a situation's posterior is wide, and falls to a floor of 0.1 as it narrows.
   - Situations where outcomes never flipped (Luna, after a flagged design rule) reach the floor quickly.
   - Situations that flip often (after a failed public check) stay paired, as `reach-control-20261218` already requires.
4. **Decide from the posterior.** `reach.py decide` reads the area and protected allowances from an upper quantile of the posterior, replacing the fixed 2 and 0.
5. **Re-decide and roll back.** After each update, re-decide every earlier generation from its stored continuations, at zero tokens. An acceptance that no longer holds rolls the lineage back to the last parent that still holds, and the reason is recorded in the lineage. This is the price of starting before calibration. Early acceptances are provisional, which they already are for release.
6. **Implement:**
   - `reach.py continue --pair-parent Q` runs the paired continuations.
   - `reach.py calibrate` folds continuations into the posterior.
   - `decide --allowances posterior` makes the decision from it.
   - `reach.py redecide` re-decides the stored lineage.
   - `reach_cost.py` simulates rollback frequency and cost under the measured Luna rates before any live run.
7. **Saving.** The separate control (1.42M tokens on Luna, about 50 minutes locally) disappears. Each generation pays for q times its reached runs in parent continuations, and that cost falls as the posterior narrows.
8. **Disproved if**:
   - the posterior stays wide in the situations candidates act in, so q stays near 1 and the cost has moved rather than shrunk, or
   - the simulated rollback rate makes later generations wasted.

### Phase 3. Fold the agreement check into the transfer check

The agreement check asks whether a verdict from the reach method matches a verdict from whole runs. A transfer check is owed anyway after an acceptance: the accepted candidate and its parent run whole on held-out tasks. The stopped run did this in 36 attempts, about 70 minutes.

- Run the transfer check only after an acceptance. Count each one as an agreement observation, and accumulate agreement across acceptances.
- **Saving:** the 3M-token ceiling at generation one becomes zero until something is accepted. After that it is a check that was owed anyway.
- **Disproved if** a reach acceptance and its whole-run result disagree beyond whole-run noise. That is the existing reopen condition of `reach-evaluation-20261218`.

### Phase 4. Stop a generation's continuations as soon as the decision is known

This acts on the number of continuations per candidate.

1. Run the reached runs in random order. After each one settles:
   - **Curtailment:** stop when no outcome of the remaining runs can change the decision. This is exact and carries no error cost. Most proposals are rejected (5 of 5 locally, 1 of 1 on Luna), so they should end early.
   - **Anytime-valid test:** replace the fixed one-sided sign test with an e-value sign test, which stays valid under optional stopping (Turner and Grünwald). Accept or reject when it crosses its threshold.
2. Run first the reached runs that can decide the most: the parent's stored failures, which are possible wins, and runs in protected families.
3. **Implement:** `reach.py continue --sequential` calls the decision after every settled run. `reach_cost.py` simulates the expected number of continuations and the acceptance and false-acceptance rates against the current fixed rule, with 2,000 seeds per case as before.
4. **Gate:** the simulated false acceptance and hidden one-area-loss acceptance are no worse than the fixed rule's on the same simulated case. (Corrected December 19, `reach-cost-20261219`: the earlier "0 to 2.6%" came from the December 18 case whose useful part gained 2.10 net points; when the useful part gains 4.71, the fixed rule itself accepts the hidden one-area loss 17 to 23% of the time in the clean-pass situation.)
5. **Disproved if** the simulation shows that the e-value test loses so much power that more candidates are needed per acceptance than continuations are saved.
6. **Status, December 19** ([result](../results/2026-12-19-reach-cost.md)): built as `reach.py continue --sequential` with exact stopping, a corrected `--early-accept` (advance only once every reached pass has settled) and `--sample-passes` (exact hypergeometric bound on unrun passes). Simulated on the clean-pass situation: a no-effect rule 4.54M to 0.72M tokens, a useful rule 4.81M to 3.41M, hidden one-area-loss acceptance 18.4% to 20.9%. Not yet run on the model.

### Phase 5. Shared random numbers where the provider takes a seed

This acts on the number of continuations needed for the same power. It is a provider capability with a fallback, per the model-agnostic rule.

1. Phase 0 records the seed of every call. A parent continuation and a candidate continuation from the same state use the same seed for the same call index. Without a seed (Luna through the Codex CLI), Phase 2's unseeded pairing applies.
2. **Verify on the PC build before relying on it:**
   - The same request with the same seed must give the same reply with the prompt cache on and off. The server reuses cached prefixes, which can change the floating-point results.
   - Find how llama.cpp b12556 turns the seed into token choices, and whether two different prompts with one seed draw correlated tokens.
3. **Measure:** in Phase 2's paired continuations, alternate seeded and unseeded pairs for one generation. Compare how often parent and candidate agree.
4. **Saving:** if the outcomes correlate, fewer continuations reach the same confidence. The size is unknown here. The 2.3 times figure in the literature comes from a toy example.
5. **Disproved if** seeded pairs agree no more often than unseeded ones. Then drop the phase and keep the seed record only for reproducibility.

### Phase 6. Spend runs only where a candidate can win

This acts on candidates per acceptance and continuations per candidate.

1. **Keep the free screen.** `reach.py screen` already rejects a candidate whose reach holds fewer stored failures than the gain needed, at zero tokens.
2. **Give proposals a surface with small reach.**
   - The stopped local loop could edit only `KERNEL_WORKSPACE_PROMPT`. That changes the first request, so every run is reached and the reach method saves nothing.
   - A rule that fires on an observed situation ("after a failed public check, send this message") reaches only runs in that situation.
   - This needs the kernel support listed as blocker 6 in [state.md](../../project/state.md). It is the largest structural saving: a rule's cost scales with its reach, while a prompt rewrite's cost scales with the whole panel.
3. **For candidates that do change the first request,** use whole runs only on informative tasks: those with bank pass rates between about 0.2 and 0.8 (Fluid Benchmarking, active testing). Weight the result so it still estimates the whole panel. The stopped run had 4 evolve tasks that H0 failed on all six runs.
4. **Remember rejected mechanisms.** Keep the mechanism ledger and duplicate gate drafted in `local-multigen-stopped-20261218`, so the proposer cannot pay to test a rejected idea again. It proposed the same mechanism five times.
5. **No LLM judge for now.** SIFT's gain came from a judge stronger than the coding model. A weaker judge chose worse agents. A local model judging its own changes has no validation here.

### Phase 7. Fewer generated tokens per continuation

This acts on generated tokens per call, which is about 91% of local time.

1. **Free closing report on the kernel route.** It is already built for Luna, where it cut 35.0% of tokens and changed 4 of 286 grades. Port it through Phase 0's replay layer. First measure, from `usage.jsonl` and at zero tokens, what share of local generated tokens falls in closing calls.
2. **Reasoning budget.** Local runs use xhigh effort, with a reasoning budget of about 4,100 tokens per call. Lowering it changes the harness being measured, so it is a candidate for the loop to test, not an evaluation shortcut. The added-pass price rule already rewards a cheaper candidate that keeps its passes.
3. **Not planned:** early stopping by a predicted outcome (EarlyEval). Its 1 to 2 point systematic shift is as large as the effects being judged.

## Expected cost after the plan (targets, not measurements)

The Luna-derived token counts are converted to local time at the measured 123 s and 57,000 counted tokens per attempt.

| | Today (estimate) | After Phases 0 to 3 | After Phases 4 and 5 |
|---|---:|---:|---:|
| First generation | 3.5 to 4 h | about 1 to 1.3 h (candidate plus paired parent at q = 1) | about 35 to 55 min, if early stopping and seeds save 25 to 50% |
| Later generations | about 40 min | 45 to 60 min, falling toward 40 as q drops | about 20 to 30 min |
| One time | none | bank: 0 if old runs replay, else about 5 h | same |
| Per acceptance | none | transfer and agreement check, about 70 min | same |

What decides whether these targets hold:

- the local reach sizes (unknown until Phase 1),
- the local flip rates (Phase 2),
- the correlation gained from seeds (Phase 5),
- the stopping gain in simulation (Phase 4).

Phase 6's small-reach rules are the largest lever and the least predictable, because their cost depends on what the proposer writes.

## Order of work and owner approvals

1. Phases 0 and 1: code plus offline gates. One live check on the local model: record about 15 fresh attempts in the new format (about 35 min) and replay them.
2. Phases 2 and 4 in simulation (`reach_cost.py`): no model.
3. One live local generation using Phases 0 to 4. The owner sets the token or time ceiling.
4. Phase 5's seed check, in the same live window as step 3 where possible.
5. Phases 6 and 7 after the first live generation, when the measured costs show where the time goes.

Before any live step, record a decision in the PC log and rewrite [state.md](../../project/state.md), as AGENTS.md requires.

## What would change this plan

- **The local harness cannot replay** (Phase 0 gate): reach is unavailable on the local model. A generation falls back to whole runs on informative tasks with a stored baseline. The 3-day independent-evaluator path stays unaffordable.
- **The posterior flip rates stay high:** pairing stays at q = 1, and the saving comes only from Phases 4 to 7.
- **A reach verdict disagrees with its whole-run transfer check:** stop using reach verdicts for acceptance, as `reach-evaluation-20261218` already says.
