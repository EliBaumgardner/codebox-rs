# Local write delivery and the first-edit retry

**The earlier correction worker wrote files in 11 of 12 attempts. The revised worker recovered the missing write in a targeted replay, changing both authorized files. The replay still failed compilation.** Keep the revision in development. The replay and the direct CLI smoke check are separate from the 36 scored attempts.

## Completed comparison

The [receipts and file-change audit](2026-12-16-first-edit.json) cover `runs/local-check.UmpPGgk8/run`. We compared the submitted file hashes with the starting copies on the authorized paths. The same six C++ tasks ran twice on each configuration. All three used the 804-token reserve. Only the last configuration enabled a public check and one reasoning-off correction after a failed check.

| Configuration | Changed source | No write | Independently correct | Incorrect edit | Correct with answer | Tokens |
|---|---:|---:|---:|---:|---:|---:|
| 804 control | 12/12 | 0 | 7 | 5 | 6 | 519,142 |
| Identical 804 control | 11/12 | 1 | 6 | 5 | 5 | 710,671 |
| 804 with earlier correction | 11/12 | 1 | 6 | 5 | 5 | 607,801 |

All 36 scored receipts replayed. All 82 calls with a numeric cap preserved 804 tokens or as much space as the remaining reply allowed. Two setup probes passed and were excluded. An initial setup under `runs/local-check.W1dsOPdF` closed before scoring when search let the model edit without first reading. The replacement setup required a separate read on both probes. The scored schedule, binary digest, profiles and task inputs were unchanged.

There were two missing writes, one on analysis_handoff and one on rate_bridge. Neither attempted an edit. The earlier worker showed no measurable delivery advantage over the controls. Its accuracy equalled one control and trailed the other by one pass. With only six selected families this does not show a general accuracy loss.

Four failed public checks triggered corrections. All four rechecks failed. The model used 374 of 2,415, 220 of 2,730, 541 of 2,450 and 817 of 3,185 available reply tokens. One compile error became an unresolved destructor at link time. Another replacement dropped a required function and was blocked. A separate orphan_voice change passed the public example and skipped an adjacent removal during independent grading. These mechanisms call for different fixes. The data do not identify disabling reasoning as the cause.

## Targeted verification of the revision

On `1.analysis_handoff.checked`, the worker had read five files. Its third reply ended at the generation limit with 3,372 visible characters and no tool call. The restart logic only handled an empty reply. The old worker therefore recorded an answer without submitting anything.

The [focused retry](../guide/token-optimization.md#focused-first-edit) retains the request and read results, omits the truncated explanation from the next model view and offers one attempt on the original clock. The revised post-edit correction can use bounded reasoning. No guardrail was removed.

- **Worker replay.** In `runs/focus.vUyqUdvB/replay`, replaying the previous three responses and subtracting 103 elapsed seconds left a 1,470-token allowance with a 666-token reasoning cap. The live local model wrote `deliver.cpp` and `loader.hpp`. After the check failed it received one bounded correction and a tools-disabled final call. The recheck and independent grade failed on use of a deleted move-assignment operator. The harness reported an unresolved failure. No scored follow-on comparison was started.
- **Direct CLI.** A disposable C++ project used a scripted read and a text-only length cutoff. The ordinary control left the file untouched. With the 804 profile the real model received only the edit tool and changed a doubling function to `return 2 * n;`. The result compiled and passed both signed examples. The CLI never automatically ran the project's check script. The local records are under `~/scratch/test-conditional.kKxDBcl0/direct1`.

This verifies one recovery mechanism, not a new success rate. Reconsider a default only if matched work shows fewer no-write attempts and preserves independent correctness, prior successes, safety, latency and cost. Do not mix the replay into either arm's scores. No production deployment was made.
