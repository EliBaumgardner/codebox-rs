# Luna Low and provisional harness edits

December 17, 2026. **Retain the trusted harness.** A reversible branch can give an uncertain idea a second chance. The tested procedure still misses most useful finalists. The experiment supplies no evidence of an improved live harness. [Protocol and commands](../guide/luna-branches.md) and [aggregate evidence](2026-12-17-luna-branches.json).

## Four real Luna attempts on an unchanged build

The [diagnostic](../luna_unchanged_block.py) used four unchanged copies of the same frozen native H0 on the exposed FrameClock C++ repair. The requested model was GPT-6 Luna Low on CLI 0.178.0. Provider revision is opaque. The scripts verified the image, host, native executable, prior task controls, four scripted controls, trace, submissions, CLI responses and independently repeated grades. Seven live calls consumed 121,113 reported input and output tokens. No assignment was repeated. Receipt replay issued no additional model calls.

| Copy in execution order | Grade | Calls | Reported tokens | Seconds |
|---|---|---:|---:|---:|
| Baseline | Passed | 3 | 53,999 | 43.403 |
| Control | Passed | 2 | 34,808 | 28.268 |
| Copy A | Missing edit | 1 | 16,569 | 19.773 |
| Copy B | Missing edit | 1 | 15,737 | 5.607 |

All four received read, edit and write tools. Both successful copies requested actions and passed the public and independent checks. Copy A put a proposed action list in the narrative text while its authorized top-level operations list was empty. Copy B described a blocker and returned no operations. The [earlier intervention](../guide/paired-screen.md) addressed the distinction between a typed operation and prose. Keep that boundary. The cheap attempts here delivered nothing. One selected, previously exposed case cannot establish Luna's success rate or a candidate benefit.

The raw receipts are under `unchanged/trials/trials/frame_clock.0.{baseline,control,copy_a,copy_b}/0` in the evaluator run. For the descriptive follow-up, inspect the last agent_message in each missing submission's first CLI response, test whether the top-level operations list is empty and count a nested list only when the full text field parses as an object with nonempty operations. All 34 missing CodeBox edits in the original 432-slot inventory had an empty first list. Six carried a nested list. Never execute nested content. No later answer was reclassified. Of 135 independent-copy pairs on the 45 complete families, none had exactly tied spend. In 20 pairs the second copy alone succeeded, and only one of those 20 cost no more. The earlier and current protocols differ.

## How far a five-point improvement got

Each of 10,000 synthetic searches per generator offered every proposal a five-point improvement in verified first-attempt quality. That deliberately favorable assumption isolates selection. It cannot predict how often Luna will generate useful edits. The simulator used 270 actual GPT-6 Luna Low outcome, token and timing records from the two unchanged arms of 45 complete families. It resampled whole triples or separate recorded attempts. All four search lanes received the same seeds. The previous 432-slot inventory and 288 executed paired intervention assignments replayed against their respective CLI records. The adapter gain and cost hold both reproduced.

| Recursive provisional lane, out of 10,000 | Whole triples | Individual draws |
|---|---:|---:|
| Extended an uncertain edit | 4,843 | 4,962 |
| Reached validation with at least one candidate | 7,362 | 7,432 |
| At least one positive validation difference | 6,527 | 6,265 |
| Positive and within token cost | 3,603 | 3,442 |
| Also no loss on any validation family | 226 | 52 |
| Independent quality signal | 223 | 43 |
| Also within final token cost | 114 | 24 |

The first row counts extensions in the second cohort. The next row includes both cohorts, including direct proposals. The [matched-seed audit](../rrsi_branch_audit.py) found the largest loss between positive, cost-compliant validation and the requirement that no family decline. The latter rejected 3,377 and 3,390 of the remaining searches. A loss can represent ordinary sampling variation or a real regression. The study cannot classify an individual loss. Preserve every protected-task veto.

- The strict recursive comparator produced one and zero nominations. The new provisional path produced 1.14% and 0.24%. This strict comparator uses the same tournament budget and a paired gate on survivors. Its denominator and opportunities differ from the earlier single-edit 0.22% study.
- When the same gains are available independently of the parent, recursive and fixed-base provisional results coincide by construction. When an edit helps only after one precursor, the recursive branch had 38 and 11 useful nominations. Fixed-base had none. The assumed interaction gives recursion an advantage by construction, so this verifies reachability only.
- In 10,000 null searches per generator, there were zero spurious nominations across the four matched lanes. The simultaneous one-sided upper bound was 1.49% rounded upward. Low sensitivity makes a low false-positive rate unsurprising. Neither generator met the 80% detection requirement. Forced identical realized spend raised nomination to 19.86% and 5.10%. That diagnostic does not justify assuming identical cost in operation.
- In a separate [post-study check](../rrsi_finalist_check.py), a known improved candidate went directly to the 300-family comparison on 2,000 other synthetic seeds per generator. The paired rule saw 1,945 and 1,798 signals. Only 922 and 865 also met the cost requirement. That isolates a second source of lost decisions after validation. These rates are conditional on the archived cost and outcome distributions. The simulator never treats synthetic slots as new real families.

## Limits and reopening conditions

The study used 94,000 matched seeds and four lanes, including 1,000 per stress condition per generator. The [tournament](../rrsi/branches.py) enforces expiry, distinct mechanism slots, protected checks, confirmed-parent isolation, disjoint synthetic panels, one locked finalist and H0 fallback. The [simulation](../rrsi/luna_branches.py) supplies mechanisms, activations, quality changes and a stable anchor. It does not measure proposal quality, compiler or activation failure rates, or hidden harm detection. Injected failures check control flow. Cohort generation, independent replications and real release grading are outside these estimates.

Next compare an aggregate validation rule with independent rechecks of observed ordinary losses. Include injected localized regressions, a stable protected set, and a known no-change control. Distinguish an absolute provider ceiling from the uncertainty of a relative cost estimate. Do not relax either active requirement based on these results. Freeze the redesigned analysis before using independent seeds. Reopen only with replicated sensitivity and study-wide risk bounds, actual family supply, native evidence and approved spending. No grandfathered readiness, private opening, search dispatch or production change follows from this study.

## Evidence and checks

The evaluator owns `~/runs/luna-branches.b8kk4xPS`. The comparison and Mac-driven repeat produced byte-identical manifests and results. The result SHA-256 is `8a326b88549933e6e6f04352ed5a82b65e90ea8dbf31db403e7beb6e8398606e`. The builder owns `~/scratch/luna-branches.7Triiw6c/current`. Two isolated builds from frozen source `8e2815c0` produced the same binary `85154597`. Native duplicate-read references were on. Scripted grading passed the saved fix, failed malformed code, distinguished missing edits and removed 237 bytes on a duplicate read. Concurrent edits to local-model recovery after the freeze are outside the measured binary. The experiment leaves the installed release at `a401d918`.

The focused suite passed 106 tests. The full Python suite passed 312. Both frozen builds and the separate workspace check passed 393 Rust tests. Boundaries passed. Both required Clippy checks passed with warnings. The implementation reuses the existing paired test, archived CLI audits, campaign isolation and native verification. No turn mechanism was added to Rig.

