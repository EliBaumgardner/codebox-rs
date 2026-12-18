# Testing two C++ rules before the first repair

December 17, 2026. **The initial notice saved 139,951 raw tokens across six exposed repairs. Keep it experimental.** It preserved the same four verified repairs and all six edits. One previously held failure became a confident incorrect answer. Neither arm went over budget. The comparison cannot demonstrate prevention of rare overruns.

[Research, evidence and fixed pilot](../guide/gate-notice.md), [paired receipts](2026-12-17-gate-notice.json) and [why stopping early failed](2026-12-17-checkpoint.md).

## Intervention and result

The 33 first-edit exchanges with a comment or ternary finding represented 22.9% of the earlier 144 attempts and 37.9% of their tokens. All three overspends were in that group. The installed worker checks those rules after edits. Its first request named the check but omitted these constraints. The candidate added only this initial instruction.

> On changed C++ lines, use if and else instead of ternary expressions and add no code comments. Preserve unrelated existing code and comments.

Both arms used the signed sequence 1 binary, state-aware delivery, independent Luna Low CLI 0.178.0 sessions, the same worker requests before adapter rendering, the same checks and full follow-up review. The [compact review](2026-12-17-luna-prefix.md) was off. Each arm used one draw on each family. These deliberately selected development tasks are exposed. The notice could change every first action. Pairs do not share a draft or a completion.

| Paired outcomes | Control | Notice |
|---|---:|---:|
| First edit with either targeted finding | 3 | 1 |
| Calls | 22 | 16 |
| Raw tokens, cached input included once | 422,885 | 282,934 |
| Cached input | 232,512 | 173,952 |
| Tokens per verified pass, all attempts charged | 105,721 | 70,734 |
| Verified / incorrect / missing | 4 / 2 / 0 | 4 / 2 / 0 |
| Answers / answered passes / holds | 4 / 4 / 2 | 5 / 4 / 1 |
| Median and maximum seconds | 40.19 and 61.28 | 26.37 and 58.59 |

- MappingHistory still used a ternary with the notice. Both versions passed, using 74,969 and 70,667 tokens.
- ResponseArgs lost the ternary finding but remained held for a 156-line function. Both versions failed the nested argument replay despite a passing example. Tokens fell from 121,226 to 78,810.
- LiveRule passed twice with neither targeted finding. Tokens fell from 70,014 to 33,391. This accounts for most of the saving on successful work and weakens a purely rule-based explanation.
- ChunkCodec went from 92,261 to 34,979 tokens. Both submissions failed. The control failed the public example and stayed held. The revised answer said the contract was satisfied after passing the example. Independent verification rejected it.
- ArrowFade and PreviewPause both passed in both arms without the targeted findings. Tokens rose by 83 and 589. ArrowFade took 22.71 seconds with the notice versus 16.63 seconds without it.

The two failed pairs account for 99,698 tokens, 71.2% of the difference. On the four successful pairs the reduction was 40,253 tokens (19.2%). One pair accounts for 36,623 of that. Task difficulty, draft variation, caching and client work are plausible contributors. The comparison overlapped workspace checks on the PC. Treat latency as descriptive. No claim about subscription charges, fresh repositories, causal savings from removing a specific finding, or the rate of budget failure follows.

## Why an extra answer is a regression here

The [five-byte regression](../tests/fixtures/gate_notice/literal_tie.cpp) distinguishes two equal-cost representations of input 1, 2, 2, 2, 3. The contract prefers the longer first literal when the first records are both literals. In an isolated post-study check the control produced 4, 1, 2, 2, 2, 3. The revised encoder produced 0, 1, 128, 2, 0, 3. Its forward literal scan only updated on strictly lower cost. The control was incorrect elsewhere. Do not award it a pass. This witness was derived after grading, is separate from the pilot and must stay out of future independent sampling.

The two separate FrameClock delivery probes both saved files and failed functional checks after a successful example. The control failed a detach-count test and was held. The notice failed the mutable callback count and returned an answer. The probes used 107,174 and 34,885 tokens. All 44 calls including probes cost 847,878 raw tokens. There were no missing charges, unstarted slots or retries. The overall 2.8 million token reference and per-attempt limits held. The first probe's valid failure printed a diagnostic after its JSON. The initial driver stopped parsing. The corrected driver checked that exact diagnostic and the saved plan, recomputed the receipt and resumed untouched slots after its local operator import was available. The original freeze and both driver versions remain archived.

## Reproduction and decision

The evaluator holds ~/runs/luna-checkpoint.6GskjDtC with current and notice controllers, notice.lock, drive_resume.py, pairs and checked. The [variant builder](../gate_notice.py) changes a copied adapter. The [Mac runner](../drive_gate_notice.py) runs preselected probes and pairs with the signed production operator. Do not dispatch to reproduce the report. In checked, set PYTHONPATH=../current:.. and run python3 gate_notice_report.py .. NEW.json with a fresh file. The [report](../gate_notice_report.py) checks identities, first requests, usage, evidence digests and the arm comparison. Post-study review_pairs flags a new answer without a verified pass for inspection. It makes no inference about prose. Recalculation reproduced the original records exactly and separately flagged ChunkCodec and the FrameClock probe.

Keep the state-aware production test default. Do not automate search or promote this intervention. Test evidence-limited final reporting and independent contract cases before extending the notice. Reopen after disjoint repeated work with retained correctness, no unsupported claims, matched delivery, independently bounded spend and latency and either a reliable invocation limit or demonstrated completion under the full screening budget. Keep the shortlist and release gates separate.
