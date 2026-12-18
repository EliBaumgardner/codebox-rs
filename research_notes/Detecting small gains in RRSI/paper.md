# RRSI primary evidence and implementation audit

## How did RRSI accept edits?

### Takeaway

The paper's search can replace an incumbent with a lower measured score. A high-water mark limits drawdown, and reduced cost or introducing a new class of structural mechanism can justify a noisy change. The stronger empirical evidence concerns the eventual harness. Conditional exploration is plausible. Treating any apparent improvement as safe is unsupported.

### Cited Findings

- Coverage included [the full v3 paper](https://arxiv.org/html/2609.24972v3) from abstract through sections 1–6, limitations, references and appendices A–F, equations 1–17, both algorithms, tables 1–9 and figures 1–4. Cross-checked [PDF](https://arxiv.org/pdf/2609.24972v3), including Table 5, figure labels and acknowledgements in title footnote. [Version history](https://arxiv.org/abs/2609.24972) lists v3 October 4, 2026. The 61 bibliography items are split between the two reference notes. See [entries 1–28](references-01-28.md) for reading depth and differing versions.
- [Sections 1–3 and appendix D](https://arxiv.org/html/2609.24972v3#A4) fix model weights. The search reuses a finite development suite, compares measured mean scores and relative token costs, keeps the highest score of accepted incumbents and reranks candidates on that same suite. It allows all harness components to change. The coding setup uses Terminus-2 with Opus 4.8 in execution, proposal, analysis and criticism. The other two setups use a ReAct loop with tools and context management. [Section 4.1](https://arxiv.org/pdf/2609.24972v3#page=7).
- [Algorithm 1 and equations 4, 9–14](https://arxiv.org/pdf/2609.24972v3#page=19) narrow the number of coordinated edits over time. Mechanisms carry component, hypothesis, diff, score and cost changes and winner flag. All edits bundled in a candidate share its outcome. An admissible loser is recorded as unselected. Stall detection over three rounds reserves one of two candidates for an unexplored component. A recently unproductive component is marked for a possible deletion proposal. The regularization terminology is analogical. Criticism examines the diff before scoring for leakage and inert machinery. The authors allow examples in the rationale. CodeBox's private feedback rules still govern locally.
- [Algorithm 2](https://arxiv.org/pdf/2609.24972v3#page=20), [appendix D.3](https://arxiv.org/pdf/2609.24972v3#page=22) and [released selector](https://github.com/google-research/rrsi/blob/main/rrsi/selection.py#L75-L129) require a score at least the best accepted score minus an empirically measured tolerance, a domain guard and one cost branch. Above tolerance, relative token growth may reach 0.10 + 44.5 times the absolute score gain for coding. At or below tolerance, the released coding rule requires −15 times relative token growth plus 0.5 times novel structural types to exceed zero. Thus equal-cost, non-novel small gains fail. A cost decrease can pass despite a small loss. Novelty is counted once per previously unaccepted tool, skill, memory or subagent type. Prompt, configuration, context and control-flow changes receive no bonus. The highest scoring admissible candidate wins even if its incumbent scored better. With none admissible the incumbent persists. There is no per-parent significance test in this coding rule. [Coding configuration](https://github.com/google-research/rrsi/blob/main/domains/coding/rrsi.json).
- [Appendix E.1](https://arxiv.org/pdf/2609.24972v3#page=23) reports estimating repeat noise from the unchanged harness. Coding uses 20 rounds, 89 tasks, two attempts each, 3/178 tolerance, initial edit budget four, pruning window four. Workspace uses 20 rounds, 120 development tasks and 40 held out, two repeats and 60 criterion verdicts of about 14,100 as tolerance. Engineering uses 40 rounds, 61 tasks, four repeats, tolerance five passes from a half-split null. Cost allowances were informed by early rounds. The paper gives no search-wide error guarantee. Theoretical coding capacity at two full candidates per round is 7,120 candidate attempts before controls, smoke, analysis and transfer. [Explorer](https://regularized-rsi.com/) lists only 37 full candidates in the Opus coding run.

### Inferences

- Separate eligibility for producing descendants, advancement of a trusted development incumbent and deployment. Use existing retention, maximum spend and evidence checks as written until a different design is independently qualified. If accepted, sandbox permission should mean permission to investigate a prespecified hypothesis under capped loss, with H0 and the best independently validated build retained.
- The three CodeBox rendering functions have no evident claim to a structural novelty bonus. Test actual tool use, persisted edits, revisiting a failed check and changes in newly broken code. Vary breadth of permitted edits separately from the selector to avoid a confounded comparison.

### Gaps

- Publication-level hyperparameters cannot reproduce all released records. [PDF Table 5](https://arxiv.org/pdf/2609.24972v3#page=23) omits the three within-band weights referenced in D.3. The release supplies them. [Author response on issue 2](https://github.com/google-research/rrsi/issues/2) acknowledges that ceiling and round indexing left a last-round maximum of two edits, despite a stated target of one, and the ablation switches were unavailable at that time. [Schedule source](https://github.com/google-research/rrsi/blob/main/rrsi/schedule.py).
- [Issue 6](https://github.com/google-research/rrsi/issues/6), [issue 8](https://github.com/google-research/rrsi/issues/8) and [issue 10](https://github.com/google-research/rrsi/issues/10) report separate risks involving zero versus missing cost, mislabelled structural novelty and a cached grade coexisting with an earlier failure. Treat these reports as regression-test suggestions. They do not establish contamination of published outcomes. Public discussions did not supply independent controlled replications.

## How often did uncertain changes pay?

### Takeaway

Two of five winners in the released Opus coding path lost two measured passes apiece. The final winner extended machinery introduced in one such edit. That sequence motivates a controlled branch experiment. It cannot establish the counterfactual value of either intermediate change.

### Cited Findings

- [Official explorer](https://regularized-rsi.com/) and [underlying public data](https://regularized-rsi.com/data/evolution.js), retrieved as text and decoded as JSON, SHA-256 6328ffe686058c2be4eb102527910b30c0ac994715d1bb09bd746cb2a3c89f50. For coding_opus there are 40 proposal slots, two smoke failures, one critic rejection and 37 measured candidates. Of these, 24 failed the floor and eight failed cost. Five won. Each row below is a descriptive transcription of its decision fields, with costs relative to the preceding incumbent.
 
| Candidate | Passes of 178 | Token change | Interpretation |
|---|---:|---:|---|
| Start | 132 | Base | Baseline |
| r0A | 139 | +67.82% | Completion audit and polling |
| r1A | 140 | −18.59% | Preserve verified work and check interacting constraints |
| r7A | 138 | −3.59% | New convention reviewer, structural credit also available |
| r11B | 136 | −14.44% | Completion instructions, no novelty |
| r19B | 144 | −6.07% | Extends the reviewer to mismatches during reconstruction |

- The same [records](https://regularized-rsi.com/data/evolution.js) show r0B gained three passes but spent 26.1% more and was rejected, and r8B reached 133 with 13.6% savings but fell seven passes below the best. The explorer's Opus tolerance is 0.03406, approximately six passes. At r11B, 136 is four below 140, outside the nominal paper tolerance of three. The final 144/178 is 80.9%, while [Table 7](https://arxiv.org/pdf/2609.24972v3#page=25) reports 80.2% and 82.0%. Possible distinct evaluations or versions remain unresolved. The +130% example in appendix E.1 should not be assigned to Opus r0A. It matches Gemini's v2-it1 magnitude of +129.7%.
- [Explorer data](https://regularized-rsi.com/data/evolution.js) also list a Gemini search with two 15-step segments and one candidate per iteration, 10 selected of 19 fully evaluated with some costs absent, a workspace lineage of four selections from 32 evaluated, and four engineering selections from 20 evaluated. Gemini's second segment and engineering use 24-task screens. The engineering notes describe a paired t statistic on continuous scores alongside a pass floor. Engineering it2 is accepted at t = 0.41. None of these are interchangeable estimates of one universal selector's acceptance probability.

### Inferences

- Compare the r7A-style reviewer alone, the r19B-style extension implemented independently where possible, and the combination on disjoint new work. Log dependencies that make removal impossible. Never infer the causal benefit of a temporary decline from later recovery.
- The coding path spent approximately 5.9% more tokens per trial at the end than at the start in this artifact alone. Both score and token measurements move. A strict per-edit nonincrease rule would reject the first winner. This comparison motivates explicit research on cost caps, and gives no authority to change them.

### Gaps

- No per-winner unseen outcome or matched sequence without the intermediate changes was located in the released explorer. The public record shows accepted measured declines. It cannot show that these were true regressions or necessary investments.

## How convincing was the transfer evidence?

### Takeaway

Use the paper to choose a comparison and an estimand. The study did not establish that relaxing the gate alone causes transfer, or that exploratory acceptance is safe under CodeBox's budget.

### Cited Findings

- [Tables 3, 6 and 7](https://arxiv.org/pdf/2609.24972v3#page=24) report the main coding gain of six points on Terminal-Bench and 1.8 on SWE-bench Verified. The two final SWE-bench results were 83.8 and 83.4 against 82.0. The reported paired task bootstrap interval for the first difference was 1.1–4.0 points. The 10,000 resamples are over tasks with repeats kept together. Two searches varied proposer randomness while retaining the same task splits. A separate Gemini run improved 14.1 points on development and 2.2 on SWE-bench. Its harness increased Flash Lite on the same Terminal-Bench suite from 11.2 to 14.6. That last test changes the model while retaining the task set.
- [Tables 1 and 2](https://arxiv.org/pdf/2609.24972v3#page=9) compare with Meta-Harness, AHE, TTHE and HarnessX on the workspace setup, where RRSI had the smallest development gain. Mean transfer score was 43.6 versus H0 39.7, removing proposal regularization 41.9, removing acceptance regularization 41.0, and neither 40.3. Final workspace token use was 2.42 million per trial versus unregularized 3.80 million and H0 1.56 million, about 36% less than unregularized and 55% more than the initial harness. Figure 4 gives 26.3 steps versus H0 21.2. These costs concern running the final workspace harness, excluding the expense of finding it.
- [Appendices B and E](https://arxiv.org/html/2609.24972v3#A2) describe incompatible measures across domains. Terminal-Bench hidden tests and SWE-bench repair and preservation checks differ from Harvey's criterion-weighted grading, JobBench's weighted rubric, GDPval's preference comparisons, and APEX-Agents' 480-task binary denominator. Missing outputs are penalized. Harvey's held-out score gained 2.3 points. JobBench, GDPval and APEX gained 4.7, 3.5, and 3.7 respectively. EngDesign improved 4.9 points. Frontier-Eng improved 4.3 medal points, with 38/47 tasks offering credit after exclusions and unavailable setups. [Appendix F Table 9](https://arxiv.org/pdf/2609.24972v3#page=27) contrasts scorer-specific wording in other methods with reusable deliverable inspection before completion.

### Inferences

- The transfer evidence supports testing the entire development process with a fixed final analysis, matched compute and held-out work. Compare with equal-budget fixed-base proposals carrying the same history. Resample task families for evaluation variation and independently rerun full searches for search variation. CodeBox should additionally rotate unseen families.

### Gaps

- The paper’s abstract says a maximum OOD gain of 4.3 while Tables 1 and 6 give 4.7 for JobBench. Appendix B.5 describes 185 tasks, two orders and 204 comparisons per judge without explaining the denominator. Table 2 gives 90.7 versus 90.5 after removing proposal controls despite ambiguous prose. Individual regularizers were not isolated, and uncertainty for all contrasts between methods is unavailable. Do not convert these benchmark effects into a forecast of acceptance probability.

