# What counts as verified delivery?

[The Luna controller](../../eval-train/luna/controller.py) first compares the worker tree to the starting inventory. A path outside the editable set is a violation. [workers.verify](../../eval-train/eval_suite/workers.py) constructs a fresh submission from the starter and applies eligible changes. It checks protected paths and rejects unexpected file structure.

| Observation | Interpretation |
|---|---|
| No change in the clean submission | `missing_edit`. An attempted operation alone cannot pass. |
| Public example succeeds, independent check fails | A delivered but incorrect change. |
| Stop findings remain in the native output | The handoff is held even if the program works. |
| Grading disagrees | Inspect the protocol and `disagreement.json`. The paired path can classify an explicit assertion counterexample as failure. Otherwise withhold a valid score. |

[completion.assess](../../eval-train/luna/completion.py) checks the native answer, verifier markers and regrade. A passing `analysis_handoff` submission also receives the [loader lifetime audit](../../eval-train/luna/lifetime.py). An unresolved loader check prevents scoring. `scored` retains the functional grade and withholds a pass without verified delivery.

[Completion tests](../../eval-train/tests/test_luna_completion.py), [Read a trace](../../docs/operations/trace-review.md), [Evaluation index](../../eval-train/current/README.md)
