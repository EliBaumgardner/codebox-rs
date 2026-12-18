# What the first local test must expose

The question is whether normal CodeBox at maximum effort solves some fresh work reliably, leaves reproducible errors on other work, and sometimes reaches different outcomes under identical conditions. These observations guide workload design. They cannot certify a change or estimate average performance in an entire repository.

## Evidence before choosing cases

[Earlier study](../reports/2026-12-15-luna-72.md), archive trials.csv. Count public_pass=1, solved=1 and stress=pass separately. Of 216 assignments, 116 passed the visible example, 89 passed the locked suite and 87 passed extra checks. Among 39 problems where all setups compiled, mixed outcomes fell from 14 on the example to 12 after stress. Hidden checks improved validity but did not create more differences between setups.

TreeJev revised on 33 problems. Seven initial failures became confirmed passes (five wrong results, one crash and one compiler failure). In polynomial_taylor_shift the second body added a missing permutation after public failure. In counting_eulerian_circuits all setups passed the example, but two failed stronger checks. Four loops on one vertex with nine isolated vertices exposed a plausible incorrect determinant. Preserve both opportunities to learn from feedback and cases where a public success is insufficient. Extra attempts confound that comparison.

## Alternatives

- New contest problems would expose algorithm design. [LiveCodeBench Pro](https://arxiv.org/html/2506.11928v1) found a floor on its hardest problems. Requiring rare mathematics can hide every opportunity to improve editing and testing.
- Whole repository issues expose navigation and integration. [SWE-bench's audit](https://openai.com/index/why-we-no-longer-evaluate-swe-bench-verified/) found implementation-specific tests rejecting valid work. An issue [report](https://github.com/SWE-bench/SWE-bench/issues/684) also identified environment skips misgraded as failures. Use whole builds for transfer where dependencies are reproducible.
- Start with executable components from real sources. Remove an implementation with substantial decisions or reproduce an actual bug. A small slice allows independent answers, alternate correct edits and adversarial inputs. It gives away location and omits system integration. [EvalPlus](https://arxiv.org/html/2305.01210v2) motivates checking overlooked behavior. [Harness effects](https://arxiv.org/html/2609.32459) vary by task and model. Neither establishes difficulty here.

## First development block

Choose before local results. SequenceTree row assignment tests collision handling, bounded state and reuse. Kit-Cat matching tests weighted nearest-neighbor search across state changes against exhaustive calculations. Kit-Cat publication tests reclamation across playback boundaries, including a final replacement. Keep their scores separate. The two Kit-Cat cases share a product. No independent population inference. Reduced dependency interfaces and deterministic timer dispatch limit claims to the extracted code.

Run three randomized pairs per task on identical unprofiled CodeBox builds at xhigh, one solver at a time. Keep the 16,384 window, 4,096 fitting reserve, 600 second deadline and no retries. Independent clean grading and regrade. Track missing edits separately. Stop on invalid evidence. Examine hidden-only failures, public feedback, compiler errors, cost and matched disagreement separately. Report every assignment.

## What changes the decision

Stable successes with recurring correctable errors in different families warrant fresh replication. If reliable passes exhaust the opportunities, expand the missing decision or require cross-component changes. If nothing works, inspect prerequisites and supply surrounding implementation. If delivery dominates, isolate that obstacle. Preserve each version. Do not select just the misses.

Keep a fixed comparison sample and a separate diagnostic sample where a proposed mechanism can act. Check the mechanism on traces. New families must confirm any general claim. [RRSI](https://arxiv.org/html/2609.24972v3) separates development gains from transfer. [Matched-budget analysis](https://arxiv.org/html/2607.12227) cautions that more attempts alone can explain apparent gains. Report tokens and time alongside correctness. [Paired differences](https://arxiv.org/abs/2411.00640) retain the task match. The existing rule needs at least five favorable independent families even without losses. This block can diagnose difficulty, never qualify a candidate.

## Follow-up on visible feedback

While the first block was running, I compared successful and unsuccessful traces from the earlier 22-exercise PC study. In the 19 exercises that always passed, 18 of 190 attempts showed a failed assertion after an edit request. All 18 issued another edit request. In Alphametics, Connect and Two Bucket, three of the 13 successful attempts showed this sequence too. Seven of the 16 failures showed an assertion. Only one of those seven issued another edit request and all seven ended with `finish_reason=Length`. One further trial with an assertion was invalid. The groups are retrospective, at the previous reasoning setting. These are tool requests, not proof the edit applied or the diagnostic caused a recovery.

Reproduce under the evaluator's `runs/full-window-7DizoV8d`. Read `provisional` and `overnight/replication`, including every `trials/*/0/result.json`. In each trace mark the first `run_shell` observation matching `_test\.cpp:\d+: FAILED:` by call ID after a `write_file` or `edit_file` request. Look for those tools in later records, then check the last record's `extra.unanswered`. The matcher misses other diagnostic formats.

Seeing a failure can be compatible with a perfect final score. For the fresh block, distinguish missing edits, interrupted revisions and defects that survive a successful visible check. A total score can hide which of these the harness has room to improve.

## Historical playback repairs

The first two matching pairs all stopped before editing, while both first row attempts succeeded. Test whether a working implementation with the wrong decision produces visible and hidden errors that can be revised. Keep both new cases regardless of outcome. Treat the results as a separate development study selected after these four failures. The sources share projects with the first study. No inference to unseen repositories or candidate readiness.

Use the unchanged frozen binary, image, model, xhigh, window and limits from fresh-cpp.HLY6PPXE. One worker. Three randomized pairs per task. No retries. Stop on invalid evidence. Report per-task results, disagreements, edits, public checks, independent grades, regrades, tokens and time. Determine if first-edit failure persists, implementations pass all attempts or failures expose recurring wrong decisions. Preserve every result.

SequenceTree NoteScheduler 45ce31c to 657d03d. Start with previous send methods in the revised interface. Simplify event recording and note structure, preserve budget and holder state. Public check overlaps two notes. Test other channels, reverse releases, replay, duplicates, offsets and exact space for the extra off. A mutant omits just its reservation.

Kit-Cat SlicePlayer c8b9375 to 2e1b94d. Start with previous start method. Expose existing slots in a reduced interface, leave rendering out. Test 160 layouts/requests against a rank computed from state, stored kind and elapsed time or fade. An incorrect fallback ranks by requested kind even if none exist.

Each example must reject the original and accept the incomplete fix. Both historical and alternate fixes must pass full grading. Also inspect the actual implementations. The stubs omit the host and do not prove scheduling latency or allocation freedom.
