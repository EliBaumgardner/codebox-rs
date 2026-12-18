# Running a scoped comparison

Use the [current decision](decisions.md) and [measured limits](../results/2026-12-17-stability.md). Keep original controller copies for old runs.

For a new V2 manifest select `["paired", "stability"]`. Set `target_families` to unique family names chosen from the technical mechanism before scoring. Include the same number from the ordinary common panel and each fresh block. Each needs other families too. Exclude retention, validation and research. Preserve the evidence for the predicted exposure. Run `python3 run_eval.py rrsi plan STUDY` and inspect the declared count, scoring, budgets and holds.

For `compare-selectors` use that number as `design.target_count`, four lanes and a top-level `native` object with `inventory` pointing to the pinned unchanged inventory folder and `token_cap` matching the proposed native plan. Old reports cannot authorize new scoring. The model uses archived control prices. Unseen corrections may cost more.

For an isolated observation, specify repeatable `--target-family FAMILY` only on a new `drive_round_one.py` freeze. This narrower diagnostic uses two repeats on the same tasks, compares both copies, and checks target exposure. It cannot produce a descendant. Never resume the interrupted study.
