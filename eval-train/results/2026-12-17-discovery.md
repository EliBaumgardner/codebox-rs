# Where CodeBox loses useful changes

December 17, 2026. **Start each candidate with an estimate of which failed repairs it could actually change. Use separate evidence to decide whether it is affordable and preserves other work. Keep live search held.**

The earlier state-aware adapter gained 19 verified repairs. The evaluator detected it. Its cost and overrun holds were real. The new offline comparison improves detection of a broad simulated gain, but it spends much more, overstates the opportunities available to specialized edits and does not establish that it ranks the genuinely useful candidate better. The most useful deliverable for the next change is the [receipt audit](../paired_opportunities.py), which locates the opportunities before anyone chooses the test.

**Chronology matters.** I froze and ran [the exploratory study](../guide/rrsi-discovery.md) using previous evidence before doing the broader primary research below. This was the wrong sequence. The research and [historical receipt breakdown](2026-12-17-discovery.json) came afterward. I have kept the original design and outcomes intact. None of the new hypotheses below has been scored. Repeating the simulation with new seeds checks sampling stability under its assumptions. It does not repair a mistaken assumption.

## What a candidate could have changed

The evidence here comes from the archived [paired comparison](../guide/paired-result.md), 48 development families with three attempts per arm. The revised adapter was tested on a different executable from [today’s signed release](../guide/luna-production.md). One current production repair passed. That is insufficient to estimate the new distribution. No new solver call was made.

### A better retry is unlikely to deliver five more points by itself

The adapter went from 99 to 118 verified repairs out of 144. There were 26 gains and seven losses. Of the gains, 13 replaced missing submissions and 13 replaced wrong code. The intervention changed the first prompt, operation ordering, file state and retry behavior together. Comparing their individual effects requires other evidence.

| Question about the revised arm | Observed opportunities | Implication for a new change confined to this step |
|---|---:|---|
| How often did the clarification actually fire? | 9 of 144, eight already passed | Improving only the response to the existing trigger can rescue at most one additional pass on these fixed traces, 0.69 points. |
| How often did the submitted repair fail to complete the example? | 4 of 144 | Even perfect recovery of these four final submissions adds at most 2.78 points. Earlier intermediate failures are a different population. |
| How many wrong submissions completed the public example? | 22 of 26 | Most remaining opportunity concerns behavior the example did not distinguish. Twenty failed attempts also had a successful example observation somewhere in the worker trace. |

Eight net additional passes would be needed to observe at least five points on 144 attempts. A failure to reach that threshold can be predictable before running the model. These are descriptive ceilings on saved cases assuming unchanged eligibility and no other effects. They are not estimates of the gain from changing the initial instructions or the probability of a future trigger. A missing edit remains a failure. The current [paired test](../paired/rule.py#L104-L121) can flag a quality signal while withholding nomination. The five-point planning alternative is separate from its observed two-point floor.

For a concrete example, a FrameClock repair copied the callback before invoking it. The public example passed. The copy lost the mutable counter between frames. See [both submissions and the failing check](2026-12-17-rrsi-validation.md#two-concrete-failure-mechanisms). Another repair retained canceled sample storage and passed two independent grades before a lifetime diagnostic exposed the gap. [Qualify that grader](2026-12-17-required-edit.md) before using it as evidence. More repetitions of an insensitive check can give a precise answer to the wrong question.

### Selecting past failures would have missed most of the next ones

I joined earlier unchanged A/A2 families to the subsequent paired study by task and verified fixture hashes. All 45 complete earlier families were retained. The three disputed families were excluded from this cross-study lookup only.

| Earlier six attempts | Families | Later incumbent missing | Later incumbent passes | Later revised passes |
|---|---:|---:|---:|---:|
| At least one missing edit | 22 | 4 of 66 | 54 | 60 |
| No missing edit | 23 | 13 of 69 | 40 | 52 |
| All six passed, a subset of the row above | 13 | 8 of 39 | 29 | 36 |

Restricting selection to past misses would have omitted 13 of 17 later incumbent misses and 12 of the 18 net additional passes in this matched subset. This is a descriptive check across schedules, times and host scripts. It does not prove that past success predicts failure. It overturns the assumption that the old failure list provides sufficient coverage. Use historical failures to explain mechanisms. Reserve a probability sample across currently eligible C++ work, including previously easy cases, to estimate frequency.

### The cost increase is mostly outside the obvious recovery step

The two ledgers differ by 3,182,549 tokens. Direct clarification requests consumed 202,320, just 6.36% of that difference. All calls after the first reply in the nine clarified attempts consumed 612,192. Even saving all of those tokens while retaining their outcomes would leave an excess of 2,570,357 tokens. This generous accounting bound says nothing about whether removing those calls is safe.

| Disjoint classification of calls | Original | State-aware | Difference |
|---|---:|---:|---:|
| First call, including any immediate finish | 2,331,625 | 3,347,785 | +1,016,160 |
| Clarification | 0 | 202,320 | +202,320 |
| Later final call with no operations | 2,434,402 | 3,476,767 | +1,042,365 |
| All remaining calls | 2,269,897 | 3,191,601 | +921,704 |

The 92 matched pairs in which **both repairs passed** accounted for 1,805,933 extra tokens, 56.74% of the increase, with zero net extra calls in that subset. The 61 such pairs with equal individual call counts still added 926,064 tokens. Across all assignments, 3,121,317 additional tokens were cached input. These are overlapping measurements. They do not establish why provider counts rose. Preserve total tokens including cache once and report uncached input, output, money when available, and time separately.

All three revised overruns crossed 200,000 on a final call that returned no operations. Immediately beforehand the totals were 124,342 on response_args, 160,997 on chunk_codec and 163,976 on mapping_history. The first repair failed and the other two passed. [The worker](../luna/cli_study.py#L218-L281) checks the cap between calls. Whether a call will be action-free is unknown at dispatch time. Skipping every final call based on hindsight would invalidate the result. Measure what was observable before dispatch and preserve the handoff as an outcome.

## What the exploratory comparison can and cannot establish

The [frozen design](../guide/rrsi-discovery.md) compared six rules over 48,000 synthetic searches in development and 90,000 on independent seeds. Each search matched the previous recursive provisional lane. The full design concentrated the former four-lane ceiling on one frozen finalist. It used 1,260 ordinary and 540 protected simulated families in confirmation. It gives up the four-way comparison and cannot establish the benefit of recursion.

| Replication, out of 5,000 starts per generator | Previous repeat-late, triples / draws | Full design, triples / draws |
|---|---:|---:|
| Useful nomination, broad five-point gain at equal expected tokens | 1,840 / 1,404 | 2,237 / 2,139 |
| Useful nomination, broad gain with 10% expected savings | 3,751 / 3,056 | 4,523 / 4,285 |
| False nomination under no change | 17 / 16 | 0 / 0 |
| Unsafe nomination with cumulative area loss | 2,351 / 2,273 | 13 / 30 |
| Unsafe nomination with intermittent protected failure | 3,018 / 2,403 | 0 / 0 |
| Unsafe nomination with a new rare failure in one area | 3,728 / 2,998 | 50 / 42 |

The full design detected 44.74% and 42.78% at equal expected cost. Its paired improvement was 7.94 and 14.70 percentage points, with simultaneous lower bounds above 3.51 and 10.39 points. The worst primary lower bound was 39.94%, below the 80% target. The upper risk bound on the specified scenarios was 1.69%. The 10%-savings lower bound reached 83.60% in replication and 81.93% in development. This is a separate and more favorable scenario. With the unscaled cost of replacing failures, the full design nominated only 9 and 50 of 1,000 opportunities versus 95 and 110 for the earlier rule.

**Budget matters.** On neutral gains the compact variant nominated 29.70% and 21.14%, worse than repeat-late at a similar ceiling. The intermediate design reached 42.02% and 36.50% but missed the rare-area risk requirement. Full used a mean 10,964 and 10,704 assignments per search, about 524 and 512 million simulated tokens, versus 2,591 and 2,400 assignments and 122 and 113 million for repeat-late. These exclude shared controls, build and proposal costs. We have not demonstrated a more efficient selector.

**Scarce useful edits.** With one useful proposal among eight, pooling earlier differences picked it in 515 and 443 of 1,000 starts, versus 512 and 422 with validation-only ranking under the same full confirmation. Both simultaneous intervals for the difference include zero. The full procedure ultimately nominated 261 and 216 useful candidates. The ranking hypothesis failed its test. In the broad-gain case *every* edit was beneficial. Success there mostly measures the survival of a winner supplied by construction.

## Why I would not adopt the full rule

1. **It rewards the shape of improvement that the generator assumes.** [The generator](../rrsi/validation_receipts.py#L165-L177) gives every area the same benefit in the primary case. [The decision](../rrsi/discovery.py#L63-L85) requires every observed area difference to be nonnegative. Suppose a change genuinely helps only one area. In each unaffected area with exchangeable labels, the probability of clearing the sign check is (1 + tie probability)/2. For five independent unchanged areas with negligible ties, the probability of clearing all five approaches 1/32. This example assumes independence and ongoing noise. Deterministically identical outcomes always tie. It illustrates a structural blind spot that more examples can leave intact. The real paired UI result was 17 versus 17, with three gains and three losses.
2. **The final cost rule can cap success near half.** In the replication, 4,584 and 4,463 finalists produced quality signals. Only 2,291 and 2,238 also met cost. At exchangeable total costs the sign argument above applies again. Equal means alone are insufficient to prove symmetry. Precision makes the magnitude smaller but cannot force the sign. Keep the current no-increase requirement. Report detection separately, and require a real saving or a demonstrably cost-bounded implementation to make high qualification at parity credible.
3. **The simulator supplies protection that does not exist yet.** The [price calculation](../rrsi/discovery.py#L89-L110) duplicates successful charges between arms and draws hypothetical hazards. It does not supply independent reliable repairs, realistic control instability, persistent grader blind spots or causal links between new tasks. The one-area challenge was absent from the older rule's panel. The comparison shows the value of explicit coverage under that model. It cannot show that a better statistical test discovered the hazard without coverage. The [source inventory](../rrsi/validation_receipts.py#L117-L155) contains 45 historical families. In API work none of eight passed all six unchanged draws.
4. **The exposure to overruns grows with scale.** Three of the 144 historical state-aware attempts crossed the reference. Even the 7,560 ordinary final assignments alone would need an independent equal per-assignment overrun probability no greater than about 0.00295% to finish cleanly with probability 80%, from (1-p)^7560. This is a feasibility calculation, not a forecast from three observations. The simulation starts from bounded old receipts. A clean simulated run does not establish spend reliability.
5. **The offline decision is narrower than actual acceptance.** [Version 2 selection](../rrsi/selection.py#L79-L133) compares against original, parent and running best. The live path also needs readiness and separate confirmation. Only the simulation has the new ranking and guard. No production setting, grade, parent or live rule changed.

## Research that changes the next decision

### Find one qualifying change, then establish its effect

[Good arm identification, JMLR 2026](https://www.jmlr.org/papers/volume27/24-0680/24-0680.pdf) separates finding any option above a threshold from proving which is best, including when none qualifies. [Feasible arm identification, ICML 2018](https://proceedings.mlr.press/v80/katz-samuels18a/katz-samuels18a.pdf) treats the vector of outcomes and the distance to constraint boundaries. This matters here because an uncertain cost limit and an uncertain benefit can require different evidence. A more precise success rate alone cannot decide both.

[Fixed-budget constrained identification](https://arxiv.org/html/2603.04007v1) treats independent attributes and known thresholds. [Multi-objective prompt selection](https://arxiv.org/html/2605.14553v1) evaluates adaptive elimination on summarization prompts, including XSum and CNN/DailyMail. Neither setting matches correlated first-attempt success, delivery, elapsed time and price on inherited C++ edits. Use their problem formulation. Do not import their cutoffs or their theoretical error claims.

**Next hypothesis.** Among proposals with similar expected repair quality, estimating the chance of satisfying the binding constraint will retain more truly eligible changes per unit of total search spend than sorting by raw gains or discarding any early token increase. On development data, retain a small nondominated set over repair quality and cost, with all hard vetoes applied. Use matched new families to distinguish uncertain alternatives near the relevant boundary. Reserve one untouched final comparison. [Pareto Testing, section 5](https://arxiv.org/pdf/2210.07913) explicitly separates ordering from risk testing. Its multi-configuration guarantees require valid held-out tests. For CodeBox start with one lock and no runner-up after confirmation. Reject the approach if it mainly selects cheap non-delivery, loses eligible edits at the same actual token budget, or fails when all candidates are poor.

### Decide what each problem is for

[Efficient Benchmarking of AI Agents](https://arxiv.org/html/2603.23749v1) found that intermediate historical difficulty could preserve relative ordering across eight benchmarks despite poor absolute prediction under scaffold shift. [Evaluating More with Less](https://arxiv.org/html/2611.34617v1) evaluated fourteen selection methods plus historical evidence on ten agent benchmarks. Selection for estimating average success differed from selection for finding failures. Historical mid-range selection performed poorly for several absolute estimates. These findings are compatible. A high rank correlation over many unlike agents need not distinguish two nearby versions of one harness.

**Next hypothesis.** For an edit affecting state ownership, lifecycle, numerical boundaries or interpretation of tool results, selecting on a pre-existing opportunity for that action will produce more *informative paired differences per token* than selecting yesterday's misses. Verify that the opportunity is visible before the relevant decision under both versions. Use the independent grader to label success afterward. Keep a matched sample of apparently unaffected work to detect spillovers. Use [same-task contrasting traces and cross-task checks](https://arxiv.org/html/2611.33757v1) to locate mechanisms, with separate families for confirmation. A challenge set may expose failures but cannot be counted as a random estimate of everyday benefit.

[Microsoft's trigger guidance](https://www.microsoft.com/en-us/research/articles/patterns-of-trustworthy-experimentation-post-experiment-stage/) requires checking the untriggered complement. [One-sided triggering](https://arxiv.org/pdf/2112.13299) makes the additional assumptions explicit. A new worker prompt can itself change whether an empty reply occurs. Conditioning on empty replies after that change biases causal attribution. For a retry-only intervention sharing the exact first request, the decision boundary can be eligible. For a change to the first prompt it cannot. Reject this targeting approach if eligibility changes before comparison, effects appear outside the predicted group, or enrichment fails on different repositories.

### Recover precision from valid comparisons

[Resolution Diagnostics](https://arxiv.org/html/2605.30315v1) shows why resolution depends on the paired differences and cluster structure. Its retrospective ratio is related to a Wald statistic and is not new independent evidence. [Deployment Decision Reliability](https://arxiv.org/html/2608.11323) finds substantial agent-by-task variation across three agent benchmarks. [The SWE-bench leaderboard audit](https://arxiv.org/html/2609.17394) finds many shared outcomes among leading systems. Those are arguments for measuring variation on the actual comparison, not borrowing sample sizes from a leaderboard.

[Speculative Evaluation of Stochastic LLMs](https://arxiv.org/html/2609.28560v1) allocates extra draws for a fixed benchmark mean using pilot estimates of within-task variance. It assumes conditional independence. [Adaptive generation depth](https://arxiv.org/html/2612.17256v1) instead chooses depth for later tasks from completed tasks in a sequential paired comparison. Its HumanEval evidence concerns six selected comparisons. Neither guarantees improvement on nondeterministic, multi-step C++ repairs. The repeat limit and final inference procedure stay frozen until a separate design qualifies.

**Next hypothesis.** Pair at the latest common state before the intervention can act. [Anytime coding-agent evaluation](https://arxiv.org/html/2611.22901v1) compared stopping and submission decisions on the same recorded trajectories across roughly 6,000 runs. It obtained much tighter comparisons, but its replicated cost saving did not establish quality noninferiority. For a rule that only chooses a saved patch, use the exact saved states, meter through each decision, verify public evidence and regrade the selected bytes independently. Reject replay if state cannot be reconstructed, behavior would have diverged earlier, or the final handoff is lost. For interventions changing prompts or tools before a decision, use fresh matched runs. [Coupled token generation](https://arxiv.org/html/2502.01754) would require access to sampling randomness unavailable through this Luna CLI.

### Evaluate cost and risk where they arise

[HarnessTax](https://arxiv.org/html/2612.05657v1) compared eight models in three coding harnesses on four benchmarks. Its [Codex accounting implementation](https://github.com/HarnessTax/harnesstax/blob/main/src/harnesstax/adapters/codex.py) distinguishes cached and uncached contributions. The CodeBox ledger is authoritative for the present token objective. [Item-level regression research](https://arxiv.org/html/2608.17719v1) used 50 samples per item and a calibrated null on 900 tasks. Three attempts here cannot classify every observed loss with comparable precision. Keep them visible without interpreting a noisy sign as proof of harm or a nonsignificant difference as proof of safety.

**Next hypothesis.** The reachable savings are concentrated in repeatedly transmitted context and completion work shared by successful repairs. Compare changes that preserve visible evidence and the answered handoff. Keep delivery mandatory and charge all calls. The 3,476,767 tokens spent on revised later final calls with empty actions are an accounting ceiling, not safely removable work. Covering the entire increase there alone would require saving 91.54% of those tokens. Do not identify such calls using their future replies. Reject the mechanism if it reduces apparent usage by missing work, truncating verification, changing the effective task or degrading independent correctness.

### Implementation evidence and alternatives

The existing paired ledger and guarded runner already retain the outcomes, charges and actions required for these diagnostics. [irace's manual](https://mlopez-ibanez.github.io/irace/irace-package.pdf) supplies blocked racing and adaptive capping. A [user reported premature elimination](https://github.com/MLopez-Ibanez/irace/issues/78) and the [changelog](https://mlopez-ibanez.github.io/irace/news/index.html) records delayed capping. [Optuna's documented constraints](https://optuna.readthedocs.io/en/stable/reference/samplers/generated/optuna.samplers.TPESampler.html) are evaluated after successful trials. Its [maintainer discussion](https://github.com/optuna/optuna/discussions/6745) and [reported scheduling confusion](https://stackoverflow.com/questions/78251318/optuna-hyperband-algorithm-not-following-expected-model-training-scheme) reinforce that sampler hints, pruning and immutable safety checks are different. Neither package supplies CodeBox's specific audit and protection guarantees. No new dependency was added.

## Handoff

The next decision is whether the trace and grader can identify enough correctable failures for a proposed change before allocating a search. Use separate negative controls for no useful candidate, a costly quality gain, narrow harmless gains with zero effect elsewhere, cheap missing edits, public-only success, shared grader errors and clustered protection failures. Predeclare a representative workload, trigger definition, alternative explanations, matched token ceiling, claims, margins and falsifiers. A new protocol is required. Do not reopen the empirical study based on this retrospective analysis.

- [Paired opportunity audit](../paired_opportunities.py) verifies the old inventory and paired receipts, checks fixture identity and reports outcome transitions, earlier history, public versus independent grades and charges by call phase. Use `python3 paired_opportunities.py INPUTS INVENTORY OUT` with the same archived inputs as the study and a new output file. It neither changes grades nor dispatches work.
- [Discovery decisions](../rrsi/discovery.py) implement frozen ranking, separate protected exposures, per-area checks and the paired gain test. [Study runner](../rrsi/discovery_study.py) seals the design, compares policies and checks replication. [CLI](../rrsi/__main__.py) exposes only offline discovery phases. [Tests](../tests/test_rrsi_discovery.py) check sign decisions, drift, costs, protection, seeds and accounting.
- The evaluator directory is `~/runs/luna-discovery.u7d3sYR0`. Design digest starts `678c2114bf6d`, comparison `b1c461798ac6`, replication `f5ce0f909edf`. The [aggregate file](2026-12-17-discovery.json) contains all three records and the separate descriptive receipt audit. Counts use all starts unless labeled conditional. The archive audit reconciles 432 initial and 288 paired assignments. Only the earlier executable has those repetitions. The production reference remains sequence 1.
- The discovery implementation passed 49 focused checks, 359 evaluator tests, 397 Rust workspace tests and the boundary check. Both Clippy commands passed with warnings. The later descriptive audit was checked separately against the saved ledgers. It was not part of the frozen simulation.

