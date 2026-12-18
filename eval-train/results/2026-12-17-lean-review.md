# Luna review follow-up, December 17, 2026

**The lean profile used 15,030 fewer provider tokens than the previous review profile on 12 matched repairs.** This is a 3.27% reduction across all attempts. All 12 submission hashes and all 12 independent grades matched. The preregistered median time condition failed by 0.149 seconds, so this remains a research result. Keep the existing defaults. The [machine record](2026-12-17-lean-review.json) contains the frozen design, individual receipts, call counts and audit digests.

## Outcomes

| Measured on the same 12 families | Prior review | Lean review |
|---|---:|---:|
| Raw input plus output | 459,417 | 444,387 |
| Fresh input | 201,935 | 186,685 |
| Cached input | 248,832 | 248,832 |
| Generated output | 8,650 | 8,870 |
| Tokens per independent pass, including failed attempts | 57,427 | 55,548 |
| Verified / wrong / missing | 8 / 4 / 0 | 8 / 4 / 0 |
| Answers / held | 11 / 1 | 11 / 1 |
| CLI calls | 30 | 30 |
| Median seconds through grading | 27.218 | 27.367 |
| Maximum seconds | 56.819 | 56.741 |

The eight eligible review calls fell from 81,532 to 66,502 tokens (18.43%). Each saved 1,807 to 1,985 tokens. The four ineligible cases used identical calls, which are included in both totals. The first group of six saved 7,454 tokens and the second saved 7,576. Each arm passed four in each group. A descriptive 95% bootstrap interval for raw savings across repairs was 1.56% to 6.05% using 20,000 resamples of entire pairs. Actual usage for the two live arms together was 525,919 tokens, counting the 377,885 shared tokens once. There were 53 distinct metered calls and 666,175 tokens across the live study, probes and historical follow-up. These are provider counts, not a billing estimate.

The previous 14.9% result used different work and compared review with the original adapter. Do not add the two percentages. Timing includes grading and concurrent evaluation. Median CLI-only time went from 24.362 to 23.998 seconds, but that was not the decision criterion. Five of eight triggered cases took longer overall, including a 3.952-second increase on menu_anchor. An unchanged timer median was required for advancement. No speedup or general accuracy equivalence is established.

## Failure and comparison

The prior review used 9,382 to 10,489 input tokens on ten archived clean requests. Replacing exact duplicate read bodies alone would have removed only 0 to 496 characters per request. Of two previously wrong edits with a passing example, the schema_upgrade answer had asserted the whole contract. Skipping verification, imposing a harder call cap and shortening the initial repair were excluded after the earlier loss of correct edits and an exhausted follow-up.

The [pinned CLI configuration](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/core/config.schema.json) exposes skill and environment inclusion separately. On the same saved host_abi request, the existing review spent 9,753 input tokens, omitting the local skills block spent 8,407 and omitting both local skills and environment context spent 8,236. This was an unscored single-request diagnostic. All returned a typed final answer without operations. The subsequent live delivery probe passed both arms but did not trigger the optimization.

The new profile is named `lean`. It applies only when the same first clean review would already occur. It removes automatic skills and local environment metadata in that isolated CLI process. It keeps repository instructions, changed paths, complete current files, previous source when different, checks, permissions, tool schemas and execution limits. The renderer keeps one copy of an exactly repeated user request, refers to the same catalog in permitted_operations and references full reads only when they match the current snapshot byte for byte. It preserves the original trace. It asks reviewers to state which check actually ran, the result and limitations. The evaluator reconstructs the selected prompt and verifies its digest. Other turns retain ordinary drafting and recovery.

[Cost-inefficient behavior in coding agents](https://arxiv.org/html/2609.30725v1) distinguishes redundant retrieval from repeated testing. Here the limited repeated read volume favored removing fixed overhead first. [The paired AGENTS.md study](https://arxiv.org/html/2601.20404v1) found that useful project instructions can reduce work. That argues against stripping repository guidance. [Evidence interpretation in coding agents](https://arxiv.org/html/2611.22835v1) and [validation evidence in repair](https://arxiv.org/html/2607.28871v1) distinguish a passing check from a witness to the actual defect. We graded the submitted files and examined what Luna claimed independently. The combined comparison cannot assign a causal effect to each component.

## What the answers established

All eight lean reviews identified the public check and limited its scope. For recent_files the prior reviewer claimed the contract was satisfied, though the independent menu check failed. The new reviewer described the implemented filtering and the scope of the public example. It still missed the defect. Both arms also failed onset_delay, archive_order and frame_clock, with a held answer on archive_order. No pass was lost or gained. Correct reporting does not repair code.

In a separate review-only check all ten eligible requests from the earlier study were replayed to Luna. They consumed 80,958 tokens versus 100,762 on their archived invocations, a 19.65% reduction. All ten returned no operations. Both known false positives now limited their claims to public evidence. The span_group answer even raised a possible violation, without proposing an edit. This comparison used archived controls and did not execute new repairs or establish additional passes.

## Reproduction and limits

Operator run `/home/evaluator/runs/luna-review-v2.BUXzW4Mr` used the signed sequence 1 harness with Luna Low, CLI 0.178.0 and the qualified C++ development panel. Seed 2026121717 assigned two tasks per area. Eleven families were outside the three preceding scored schedules. The seeded graph_delta repeat replaced a concurrency family with an unresolved lifetime grading gap. The entire source panel is exposed. No private confirmation occurred.

The matched runner shares a provider response only while the full incoming requests agree and the review is ineligible. Both branches execute the tools and checks independently. On eligibility each branch makes a separate live call and every subsequent call is independent. Each branch is charged its own full logical usage. The limit was six calls, 240 seconds and 200,000 tokens checked between calls. No retries or replacement tasks were used. The design compares the two reviewers on the same edits. It cannot measure independent first-draft variability. There is insufficient evidence to claim transfer to private repositories, interactive sessions or local coder.

All 413 Python tests passed, including 62 focused checks. The Rust binary was unchanged. The patch applies to the preceding review implementation. For reproduction only, set `CODEBOX_LUNA_REPAIR_PROFILE=lean` on the matching Mac study host. Keep the ordinary control and prior review profile available. Reopen adoption on independently sampled repository work with realistic activation, no lost correct edits, validated final answers, lower total tokens per attempt and per pass, and a satisfied prospective latency rule. Preserve existing budget and release holds.
