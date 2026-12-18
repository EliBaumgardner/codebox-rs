# Local C++ edit delivery on December 16, 2026

**Keep production unchanged.** The 804-token reserve produced a file change in all twelve attempts. It also submitted five wrong repairs, lost one previously passing case and used more provider tokens than either control. The owner stopped the separate follow-up after its first balanced block. No new comparison is scheduled.

[Machine-readable results and receipt digests](2026-12-16-local-delivery.json) accompany the [diagnosis and protocol](../guide/token-optimization.md#delivery-diagnostic). The original 48-family baseline had 24 correct, three wrong and 21 missing edits. All 21 missed before any write attempt and reached an output cap. The repeated diagnostics below use only six selected families.

| Experiment | Scored | Correct | Wrong | No edit | Correct with answer | Provider tokens |
|---|---:|---:|---:|---:|---:|---:|
| Original 48 families | 48 | 24 | 3 | 21 | 21 | 1,872,545 |
| Reserve control | 12 | 6 | 0 | 6 | 5 | 493,388 |
| Identical control | 12 | 4 | 2 | 6 | 4 | 418,018 |
| Reserve 565 | 12 | 6 | 5 | 1 | 6 | 558,581 |
| Reserve 804 | 12 | 7 | 5 | 0 | 7 | 719,772 |
| Follow-up control | 6 | 3 | 1 | 2 | 2 | 236,275 |
| Retain source only | 6 | 2 | 0 | 4 | 2 | 161,928 |
| Extra time only | 6 | 3 | 0 | 3 | 3 | 286,813 |

The first comparison ran two blocks. The follow-up ran one complete block out of two planned. The latter used no edit reserve. The first slot of block two, `2.build_slice.control`, was interrupted and remains reserved. Its partial usage is excluded. The remaining 17 slots never started. All four unscored delivery probes passed. The 48 main and 18 completed follow-up receipts were replayed. Unfinished work cannot establish a comparative gain.

The 804-token profile gained both console_calls draws relative to the first control and lost one orphan_voice draw. Both analysis_handoff and both rate_bridge attempts changed from missing to wrong. Two submitted repairs failed to build, one crashed and two passed the public example while missing contract cases. The three build or crash failures ended with 93 to 100 seconds still on the worker clock. The [implementation analysis](../guide/token-optimization.md#why-a-delivered-edit-can-still-fail) gives each failure mechanism.

Keeping source saved some reads but left reasoning free to use the whole reply. Extra time moved the first console_calls cutoff to 6,965 tokens, followed by two more cutoffs and no write. Both observations disprove guaranteed delivery. They do not compare either intervention combined with 804.

The next policy protects the earlier first-edit deadline and releases unused shell time only after an actual change needs checking. Measure it separately and require a gain in independently correct repairs, preservation of prior passes and no extra incorrect edits, safety, cost or latency regressions. No benchmark result here measures that policy.

The evaluator retains the underlying records in `runs/local-panel.wstSbzaH/baseline`, `runs/edit-delivery.kGOGr7LB/reserve` and `runs/edit-delivery.kGOGr7LB/followup-source/followup`. Do not resume the stopped study. Keep hidden grading files, individual workspaces and raw traces on the evaluator.

## Conditional correction smoke check

After stopping the comparison we tested the [new opt-in policy](../guide/token-optimization.md#conditional-check-and-correction) once in a fresh isolated C++ worker. Two scripted calls read `answer.hpp` and introduced `return n + 1;` for a doubling function. The trusted public check exited 1. The local model used the one correction reply to write `return 2 * n;`. The same check exited 0. The independent grader and its regrade passed and the local model answered. The pre-edit maximum was 5,075 tokens, the correction maximum was 7,105 and the tools-disabled final limit was 512. Two real calls consumed 1,964 provider tokens. The scripted setup has no provider usage.

The operator retained the trace and verifier logs under `runs/correction-smoke.4RT6L05b/smoke`. Binary SHA-256 `7e0861d2f81046e45a83618e35f74f60e970cff98210950f43e84542ca19397f`. This proves that a failed check can trigger a successful bounded correction. It gives no estimate of how often complex repairs will improve. It is excluded from both comparisons.
