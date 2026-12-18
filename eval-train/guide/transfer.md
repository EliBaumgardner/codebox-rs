# What made the prior experiment informative

**Historical evidence only.** The owner rejected reusing the same problems. Retire both staged lists. The [comparison](comparison.md) changed both model and workload, so the source of the score difference cannot be isolated.

A substantial missing decision had to fit existing callers. A solution that worked on the ordinary path could still fail under different ordering, state or input size. Transfer those properties to fresh engineering work. For example, releasing an old sample corpus at publication fails during playback, while waiting for the next publication leaks it indefinitely if no further load occurs. Test both schedules.

## Which tasks left room for improvement?

Join the archived `trials.csv` problem to PC `families.csv` task. Count `stress=pass` over every assignment within demand. Missing submissions remain in the denominator.

| Demand | Plain CLI | CodeBox | TreeJev | Missing CodeBox |
|---|---:|---:|---:|---:|
| Integration | 8/10 | 4/10 | 9/10 | 2 |
| Invariant | 10/24 | 11/24 | 14/24 | 4 |
| Synthesis | 11/38 | 7/38 | 13/38 | 10 |

Within the 24 invariant tasks, plain CLI and CodeBox both passed eight, disagreed on five, both delivered unsuccessful code on six and lacked at least one submission on five. Each setup ran once. The classifications are retrospective and families overlap across demands.

The most useful design clue is the middle group. It demands a choice across operations while leaving real helpers available. The plain CLI solved most integration tasks. On synthesis, both delivered but failed on 17 tasks. Preserve a range of demands in [new C++ work](luna-work.md). The evidence cannot isolate model, task, permissions or feedback effects.

## Historical fixture record

The [original study](../reports/2026-12-15-luna-72.md) received all 198 delivered submissions as answer text. The PC grades files. The archived port converted these to file-based repairs.

PC development directory `~/.local/share/codebox-studies/lc72.637wN8/` contains the fixtures, `cases.csv`, `sources.csv`, controls and selection records. The 72 tasks share 41 proposed families in `families.csv`. The grouping is an engineering judgment. All tasks are public development material.

- **Integration** connects existing helpers, as in mapping a subtree to a Fenwick interval.
- **Invariant** preserves a property across operations, such as traversal direction through a common ancestor.
- **Synthesis** reconstructs the algorithm under the full input bounds, as in building a dominator tree.

`split.py` prefers invariants, then integration, then synthesis within each family. This favors work constrained by existing interfaces. It breaks ties by hash and alternates families within each demand between `screen.json` and `replicate.json`. Prior Luna outcomes were known. The split uses no scores.

[Baseline procedure](local-baseline.md)

## Evidence behind the mix

In the archive, 27 answers passed the public example and failed locked checks. Among 39 tasks where all three configurations compiled, all three passed 16, some passed 12 and none passed 11 after stress testing. All three failed together on 0 of 7 integration tasks, 3 of 15 invariant tasks and 8 of 17 synthesis tasks. These retrospective groups suggest that picking only the most demanding algorithms risks a floor. The subset excludes delivery and build failures. Report all assignments in the local run.

For `vertex_set_path_composite`, the path can climb to a common ancestor and descend a different branch. Applying a segment's functions in forward order on both legs passes the visible example. The archived base answer returned 651 instead of 411 on the first hidden query. The PC control in `challenge.py` replaces the reverse query with a forward query and fails that same hidden case. An algebraically equivalent repair passes. See `challenge.log` and `challenge/forward/verifier.log`.


## PC verification, December 15

Native development checks with GCC 15.2 rejected all 72 starters and passed all 72 references on 72 examples, 533 hidden cases and 138 additional cases. All input and output hashes matched. The port keeps 21 custom judges. The controller loaded 21 screening and 20 replication families without overlap. See `audit.log`, `verify.log` and `challenge.log`. No inference ran. Only use the isolated evaluator for model submissions.
