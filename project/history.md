# Decision and evidence log

Use this page when reproducing a named result, resolving a discrepancy or recovering a document. [Current state](state.md) and [current measurements](latest-results.md) take precedence for new work.

- The [decision log](../eval-train/evaluation_decisions.json) records the original evidence, scope and supersession relationships. `python3 -B scripts/evaluation-context.py --history` prints it. A decision ID requests historical ancestry. Run `--check` without an ID for current guidance.
- The [result store](../eval-train/results/README.md) preserves structured records and raw measurements. Some dated studies use fixed protocol text as a hashed input. The files under `eval-train/guide/` are regular files at the exact paths the replay code hashes. They belong to the log. Read [the current operator index](../eval-train/current/README.md) for instructions.
- The documentation checkpoint is `08509d36581fe81421eb5cf28f12737de9ff1950`. To retrieve a document removed during consolidation use `git show 08509d3:path/from/repository/root`. To recover an evidence path recorded relative to eval-train, prepend `eval-train/`. Reproduce studies from their original frozen controller. The checkpoint does not prove deployment.

## Changes to the documentation

- December 19, 2026. Decision 93 restored the paired development baseline and separated it from the decision to accept a candidate. No release change.
- December 19, 2026. Consolidated the active guidance, results and session reading list. The complete evidence log remains available on demand. Documentation changes did not issue a new measurement.
- Restored subsystem-level explanations as short, linked pages. The architecture, operations, evidence and evaluation indexes share canonical files through relative symlinks. The default reading set remains six pages.
