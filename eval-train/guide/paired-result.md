# CodeBox delivery and paired baseline, December 16

**The paired evaluator detected an accuracy gain. The revised workflow used more tokens, so the incumbent remains the default.** This is a development result on a fixed panel. No independent confirmation, production threshold change or RRSI search occurred.

## First planned look

The [screen](paired-screen.md) compared the original CLI adapter with the state-aware revision on the same 48 C++ tasks, three fresh draws each. The CLI requested GPT-6 Luna Low. The guarded CodeBox executable, public examples, hidden graders and worker image were identical across arms. The comparison did not use plain CLI as its control. That was a different [earlier question](luna-cli2.md).

| Measurement | Incumbent | Revision |
|---|---:|---:|
| Verified first attempts | 99/144 (68.8%) | 118/144 (81.9%) |
| Incorrect submitted edits | 28 | 26 |
| Missing edits | 17 | 0 |
| All three passed | 23/48 | 31/48 |
| Passed with an answered handoff | 95 | 112 |
| Within-task disagreement | 25.0% | 20.8% |
| Reported tokens | 7,035,924 | 10,218,473 |
| Tokens per verified pass | 71,070 | 86,597 |
| Calls | 379 | 385 |

The controller executed 288 unique assignments in 969 seconds and verified every grade twice. No records were invalid or unstable. It stopped at the first planned look, leaving 288 conditional assignments unrun. The observed gain was 13.2 percentage points. Seventeen families improved, five fell and 26 tied. The 22 nonzero family differences comprised ten gains of one pass, seven gains of two and five losses of one. Of 4,194,304 equally likely sign assignments under the sharp null, 9,312 reached this gain. The exact one-sided probability was 0.00222, below the first boundary of 0.01. The descriptive family bootstrap interval was +5.6 to +20.8 points. This interval does not account for stopping.

### Delivery and variation

Thirteen of the 17 matches with a missing incumbent edit had a passing revised edit. The other four had wrong code. Thirteen wrong edits became passes and seven passes became wrong edits. Nine revised assignments used the one additional clarification and eight passed. Do not assign those improvements to the clarification alone. The revision also changed action ordering and the instructions about execution state.

The three block totals were 33, 32 and 34 for the incumbent and 36, 40 and 42 for the revision. Estimated standard deviations for one fixed-panel pass were 5.10 and 4.66 percentage points using within-task sample variation. Twelve tasks became consistent and nine became inconsistent. A descriptive paired exact test on these changes gives a two-sided probability of 0.664. The observed reduction in disagreement does not establish a dependable reduction in intrinsic variation. Cross-time drift remains possible.

The five declines were `analysis_handoff`, `damage_sweep`, `frame_clock`, `harmonic_probe` and `schema_upgrade`. Review those cases before any independent confirmation. The UI stratum tied overall. No application-wide or repository-transfer claim follows.

### Cost

The candidate used 45.2% more reported tokens and 21.8% more per pass. Cached input accounted for 3,121,317 of 3,182,549 additional tokens. Input excluding cache plus output rose by 61,232 tokens. CLI commentary appeared in 110 revised and four incumbent calls. That association does not establish why usage increased. Both arms crossed the reference budget three times. The error allocation tests quality. The cost and reference holds apply separately.

### Evidence

PC evaluator snapshot `~/runs/luna-paired.bNyMYdB6`. Plan digest `06be5f9d0dd9cdb66ce1e106abd506d43824c3e9113f7d6c1d79c611561d935c`. See `study/paired.json`, `look-3.json`, `paired-ledger.json`, `diagnostics.json` and `report.html` in the study. The first unscored probe returned proposed operations inside text. The next exposed an incorrect unscored grading command. The corrected wrapper preserves the task's actual command. The paired delivery checks then passed. The scored trials used only the corrected wrapper. The old probe directories remain separate.

Use the immutable snapshot for replay. The development files were formatted after the freeze. On the PC run `python3 paired_results.py study`, then `python3 paired_diagnostics.py study`. The report is built with `python3 paired_page.py study preflight study/report.html`. The analysis reads only recorded data. Reopen nomination only after a cost-controlled change, review of protected regressions and independent confirmation.
