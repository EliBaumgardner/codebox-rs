# Paired development detection

Use [paired/rule.py](../../eval-train/paired/rule.py) to compare versions on the same C++ requests with identical limits, model and grading. Randomize arm order independently by family and alternate across rounds. Each first attempt contributes a pass or failure. Missing edits count as failures. Preserve wrong edits and invalid evidence separately.

Sum the differences in pass counts within each family. Under exchangeability, swapping the two repeat vectors flips the family's sign. The test computes the exact upper tail over these signs. Average by repeat count and family. Repeats never create independent projects.

| Profile | Repeats per arm at each complete look | One-sided gain error allocations |
|---|---|---|
| Standard, default | 3, 6 | 0.010, 0.040 |
| Precision, explicit | 6, 12, 30 | 0.005, 0.005, 0.040 |

Divide the allocation by the number of planned proposals. For a gain require the directional test and an observed increase of at least two percentage points. This planning floor does not prove the underlying effect exceeds two points. Stop at a decisive signal, a veto, invalid evidence, futility, the last look or exhausted time. Only continue a positive unresolved result on the next complete block.

A hard violation vetoes the comparison. Increased tokens, a reference overrun or a protected decline withhold nomination under this screen. The separate [independent decision](../../eval-train/current/winner-study.md) uses tokens per verified repair. Never substitute one price rule for the other.

## Validation record

The [precision preflight](../../eval-train/results/2026-12-19-precision/checks-precision.json) measured a five-point signal on 45 fixed families. [Current counts](../../project/latest-results.md#detecting-a-five-point-gain) apply before nomination checks. See the [worked example](../../docs/evidence/precision.md) for the assignment count. The shorter standard profile does not have this sensitivity at five points.

[paired/validate.py](../../eval-train/paired/validate.py) defines the assumptions. [paired_preflight.py](../../eval-train/paired_preflight.py) checks the frozen inputs, unchanged controls and simulation limits. [drive_paired.py](../../eval-train/drive_paired.py) accepts `--profile precision` on an authorized run. A new profile or new scoring rule cannot inherit this measurement automatically.
