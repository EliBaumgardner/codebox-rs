# From a candidate to a decision

The evaluator runs outside the solver. Keep these responsibilities separate when debugging a failed study.

| Owner | What it controls |
|---|---|
| [Operator](../../eval-train/drive_rrsi.py) | Selects the remote account and controller. An offline report requires neither a builder nor a model session. |
| [Controller](../../eval-train/rrsi/controller.py) | Checks the study, reserves work, coordinates comparisons and produces a scoped decision. |
| [Worker](../../eval-train/eval_suite/workers.py) | Runs a specific binary in a temporary workspace and collects outputs under the declared limits. |
| [Independent grading](grading.md) | Reconstructs a clean submission and checks the answer against the actual files. |
| [Release tooling](../../eval-train/promotion/install.py) | Checks an approved release against the installed identity and transaction state. |

## Pick the path that answers the question

- Did a rule change the intended request? Follow [reach](reach.md).
- Did it improve a particular behavior? Use [the objective contract](objectives.md).
- Did overall delivery improve? Use [paired evidence](../../docs/evidence/precision.md).
- Can a finalist replace the parent? Check [independent acceptance](../../docs/evidence/acceptance.md), study qualification and transfer.

A change that edits prompts can affect eligibility before the expected trigger. If the common prefix has already diverged, start the comparison earlier.

[Study journal](journal.md), [Map](README.md)
