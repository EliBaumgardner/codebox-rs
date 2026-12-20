# Result records

Every measurement that informs an evaluation decision needs a record in `records/<date>-<short-name>.json`. The [current selection](../../project/current.json) lists the result IDs to display. The generator validates the complete store and renders only the selected results.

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
| `planning` | no | One line: what this means for the size or design of the next test. Retained in the record. |
| `supersedes` | no | Ids of records whose conclusion this one replaces. Superseded records leave the current list. |
| `artifacts` | yes | Paths relative to `eval-train/` of the write-up and data. |

## Publication

Follow [the update procedure](../../project/README.md#updating-the-record). Each selected result has an ID, title, scope and limit. An optional evidence link must be in its artifacts. Set `show_arms` to false for a narrative cost comparison. Superseded IDs cannot be selected. Keep full data separate from the short current interpretation.

Missing evidence fails validation. The only historical exception is a previously indexed Markdown file whose bytes match its pinned Git object. A shallow checkout needs the [documentation checkpoint](../../project/history.md) for those checks.
