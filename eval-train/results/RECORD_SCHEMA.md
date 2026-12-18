# Result records

Every test or simulation that informs a decision writes one record, `records/<date>-<short-name>.json`, in the same session as its decision log entry. `python3 scripts/results.py` checks every record and rebuilds [latest results](../../project/latest-results.md) from them; never edit that page by hand. The long write-up stays in `results/<date>-<name>.md`; the record holds the numbers a later session needs to update its view and plan the next test.

## Fields

| Field | Required | Meaning |
|---|---|---|
| `id` | yes | Same as the file name without `.json`. |
| `date` | yes | `YYYY-MM-DD` the result was recorded. |
| `decision` | yes | The `evaluation_decisions.json` id this result supports. |
| `sessions` | yes | Conversations that produced it, as `claude <id prefix>` or `codex <id prefix>`. |
| `question` | yes | The question the test answers, in one sentence. |
| `kind` | yes | `live` (real model runs), `simulation` (resampled recorded outcomes, no model calls) or `reanalysis` (new scoring of existing runs). |
| `workload` | yes | `name`, `families`, `attempts_per_arm`, `exposed` (true if the proposer or developer has seen the tasks). |
| `solver` | yes | Model and effort, or `none` for simulations. |
| `arms` | yes | One entry per configuration: `name`, `passes`, `attempts`, and where measured `wrong`, `missing`, `tokens`. Simulations put acceptance counts in `passes` and `attempts`. |
| `comparison` | yes | `test` (method), `effect` (in words with numbers), `p` (number or null), `noise` (identical-copy variation on this workload, or null). |
| `verdict` | yes | One of `gain`, `no_gain`, `loss`, `inconclusive`, `qualified`, `not_qualified`, `adopted`, `stopped`. |
| `summary` | yes | One line: the result a later session should remember. |
| `limits` | yes | List: what the result does not show. |
| `planning` | no | One line: what this means for the size or design of the next test. Shown under "Measurement baselines". |
| `supersedes` | no | Ids of records whose conclusion this one replaces. Superseded records leave the current list. |
| `artifacts` | yes | Paths relative to `eval-train/` of the write-up and data. |

## When a session finishes a test

1. Write the record and the decision log entry.
2. Run `python3 scripts/results.py` and fix any error it reports.
3. Rewrite [state](../../project/state.md) if the result changes the stage, a block or a hold.
