# Guarded rebuild recovered nine C++ repair attempts

December 18, 2026. **The development replay improved from 111/144 to 120/144 verified deliveries, a gain of 6.25 percentage points.** Six different replacements produced the nine recoveries. The 48-family archive reused a replacement for identical public requirements across attempts. No previously verified success was lost. On six newly written components both routes passed the original independent checks, and the new route used 73.2% fewer raw provider tokens. Neither observation establishes a 15-point transfer gain.

[Operator and patch workflow](../guide/rebuild-operator.md) | [Locked comparison](guarded-study/bounded/results.json) | [Patch index and token accounting](guarded-study/exports/index.json)

## What made a difference

The [previous review](2026-12-18-recovery.md) asked the solver to revise an implementation in the conversation that produced it. The FrameClock submission alternated between losing callback state and destroying the callback during self-removal. Both replacements had been tried, and telling the solver about both failures still produced the same error.

The new operator starts with a clean drafting context containing the original public contract, starter files, editable file list and available public behavior checks. It gives the model a typed implementation schema. The controller translates complete files into permitted native tool calls and reports the observed check. A second independent draft is possible when the first fails a public check or native rule. If neither works, a bounded local rewrite can draw on both, with all gates repeated. The previous version remains available. Selection has no access to the independent grade.

This changes both implementation strategy and the division of work. A model writes the source and change description. The native worker applies it. The adapter supplies a factual public check receipt. It does not buy a final model review to restate an execution result. This is a bundled comparison. It does not isolate any single change's contribution.

The [FrameClock repair](guarded-study/exports/frame_clock.patch) illustrates the difference. One draft kept shared owners in a local vector during a frame but copied the callable, losing mutable state. A second draft invoked the stored member directly but failed the ordinary public example. An automatic rewrite transferred the direct invocation to the first draft while retaining the local owners. The final version passed the original independent tests, the mutable-state check and the self-release check. A separate native rule blocked a [codec draft](guarded-study/exports/chunk_codec.patch) for a closing namespace comment. Removing that label cleared the rule without weakening it. Both changes were found during development after inspecting public failure evidence. Neither required another model call. All choices were locked before opening the independent checks.

## Full historical workload

The [original schedule](../guide/guarded-rebuild.md) included all 144 state-aware attempts across 48 development families. The public trigger identified 22 eligible attempts in 12 families. Only 19 could use the proposed replacements within the remaining per-repair allowance. The other 125 attempts kept their recorded results. Ten replacements still failed. Never interpret the count of public passes as verified success.

| Procedure on the same archive | Verified deliveries | Increment from baseline | Extra raw tokens |
|---|---:|---:|---:|
| Saved state-aware outcomes | 111 | 0 | 0 |
| One draft on ordinary public failure or incomplete handoff | 114 | 3 | 58,185 |
| One draft with supplementary triggers | 117 | 6 | 85,535 |
| Permit a second draft after a public rejection | 118 | 7 | 122,013 |
| Combine rejected drafts or normalize a namespace label | 120 | 9 | 122,013 |

These rows reuse the same candidate pool and overlap. Their token counts are cumulative by policy. The ordinary row is a restricted selection of the common pool. The draft could still see a public example or finding from the family. It is not an isolated test of the value of that information.

The other four successful replacements were [mandatory routing](guarded-study/exports/critical_routes.patch), [audio onset delay](guarded-study/exports/onset_delay.patch), [tree span grouping](guarded-study/exports/span_group.patch) and [plugin state depth](guarded-study/exports/state_depth.patch). Their contributions were one, two, two and two recovered submissions respectively. The six unresolved families were loader handoff, box dragging, figure chain, harmonic detection, response arguments and scratch leases.

Original spending was 10,218,473 raw tokens. Seventeen new drafts consumed another 122,013 tokens, increasing the combined amount 1.19%. Tokens per verified delivery fell from 92,058 to 86,171, a 6.4% reduction. Charging the same observed drafts again for every triggered attempt would imply 212,401 additional tokens. That is an accounting sensitivity, not evidence about what an independent generation would produce. The current solver and archived baseline used different CLI versions. Historical cases, public examples and the intervention are exposed. No independent confidence or deployment claim follows.

## Fresh components and cost

The [separate protocol](../guide/rebuild-components.md) used six reconstructed C++20 workloads, one per area. Before inference the starter failed, a plausible partial repair passed the ordinary example and failed independent checks, and two valid implementations passed both. The [manifest](guarded-study/additional/manifest.json) records the controls. The native recheck route and structured route used the same frozen worker and model, alternating which went first. Their submitted versions were [locked](guarded-study/additional/sealed.json) before independent scoring. The structured route required a second draft only for tempo conversion.

| New component | Native recheck tokens | Rebuild tokens | Original independent grade |
|---|---:|---:|---|
| [Tempo conversion](guarded-study/exports/tempo.patch) | 20,894 | 12,469 | Both passed |
| [Atomic resource rename](guarded-study/exports/rename.patch) | 21,432 | 6,288 | Both passed |
| [Chunked log parser](guarded-study/exports/quoted_log.patch) | 39,071 | 6,259 | Both passed |
| [Reentrant request completion](guarded-study/exports/generations.patch) | 21,620 | 6,265 | Both passed |
| [Text selection](guarded-study/exports/clip.patch) | 40,540 | 6,493 | Both passed |
| [Plugin migration](guarded-study/exports/migration.patch) | 21,602 | 6,407 | Both passed |

The [new component results](guarded-study/additional/result.json) totaled 165,159 tokens over 14 ordinary calls and 44,181 over seven rebuild calls. The ordinary total included 40,320 cached tokens, while the new total included zero. The reduction is in raw tokens, not an equal percentage of invoiced dollars or elapsed time. Recorded lane time summed to 119.3 and 110.1 seconds respectively. All 38 provider replies across both studies reconciled to 331,353 raw tokens. These tasks are deliberately small and all ordinary submissions cleared the original checks. They cannot establish a broad quality advantage on existing repositories.

### Additional checks after selection

The [property checks](../rebuild_stress.py) were added after scoring. Both valid controls and all six rebuild candidates passed. The ordinary selection toggle failed twice. When toggling [1,4) next to [4,6), the ordinary repair returned [4,6) and [1,4) in reverse order. The new repair returned [1,6), the required normalized selection. See the [small reproducer](guarded-study/boundary/boundary.cpp), [first run](guarded-study/stress/results.json) and [repeat](guarded-study/stress-repeat/results.json). Keep the earlier six-of-six scores as measured. Extra generated cases within the same task are not independent families.

## Verification and limitations

The first host attempt rejected a workspaceless proposal at profile selection, before the CLI subprocess could start. A second attempt exposed deferred tools. The operator now loads permitted tools once. The first recorded response was replayed under its exact request and identity, charging its 7,322 tokens once. The [frozen operator](guarded-study/frozen/guarded_rebuild.py) and [locked choices](guarded-study/final/chosen.json) preserve that study.

The original loader grade stalled after public success. We preserved the incomplete run, then checked the same frozen candidates under the [existing executable timeout procedure](2026-12-17-local-recovery.md). The loader hit the independent 60-second runtime limit in [both isolated runs](guarded-study/bounded/analysis_handoff/timeout.json) and counts as a failure. No replacement, re-ranking or new generation followed that timeout. The scoring code now uses that bound directly. Infrastructure failures still invalidate a result. The [regrade audit](../bounded_regrade.py) preserves the original manifest and candidate digests.

Earlier evidence remains reproducible. The [compatibility replay](guarded-study/check_replays.py) matched 30,000 existing independent comparison starts and 160,000 first-parent starts under the new source fingerprint. These do not add independent evidence. The new operator also produced a patch for the rename workspace through the exact recorded request. It matched the independently tested patch byte for byte.

## Decision

Keep guarded rebuild available for development. Preserve the existing controller, deployment rules, independent grader and automatic search hold. The desktop executable changed again during the work, from digest 078a03a1 to 93ffbfe4 and later d221bb17. The installation status still rejects an unmanaged change. The signed sequence 1 reference remains a401d918. The repair measurements used the separate development executable a172ea08. The PC passed 221 focused tests, 594 total evaluator tests, 408 Rust tests, the boundary check and both package-scoped Clippy checks. No executable was installed or rolled back during this work.

The outcome supports trialing fresh, narrowly scoped implementations after public failures. It leaves six real failure mechanisms unresolved and costs more total tokens on the old workload. More extensive evidence must come from disjoint repository work with natural test availability, sufficient headroom, repeated controls, matched cost, retained behavior and bounded full-search risk. A candidate passing public checks is eligible for evaluation only. A change to a user workspace, an inherited search parent and a signed release remain distinct decisions.
