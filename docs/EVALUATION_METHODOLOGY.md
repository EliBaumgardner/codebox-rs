# How to evaluate a harness change

Identify the intended engineering benefit. Freeze the trigger, a rival explanation and a falsifier. Separate eligibility, activation, behavior, verified outcome, retention, evidence integrity and cost.

## Match the test to the change

| Objective | Primary observation | Control that could expose a shortcut |
|---|---|---|
| [Delivery](../eval-train/current/grading.md) | Authorized change, independent tests and native handoff | Green example with a broken requirement |
| [Recovery](../docs/architecture/repair.md) | The same check passes on the corrected artifact within limits | Unchanged retry recovers too |
| [Guard](../docs/architecture/guards.md) | Denial before a prohibited effect and legitimate actions allowed | Always blocking, aliases and transient writes |
| [Logging](../eval-train/current/logging.md) | Witnessed events and charges match emitted records | Missing, duplicated or falsely successful event |
| [Tools](../eval-train/current/work-orders.md) | Expected workspace transition | Stale source, partial effect or wrong directory |
| [Efficiency](../docs/evidence/cost.md) | Lower resource use per assignment with acceptable quality | Skipped task, uncharged failure or worse delivery |
| [Context](../docs/architecture/context.md) | Correct use of the current fact or file version | Superseded data after compaction |

## Feasibility before inference

Use independent C++ families, separate discovery from confirmation and include protected successes. Verify [case selection](../eval-train/current/selection.md), [study design](../eval-train/current/design.md) and [accounting](../eval-train/current/generation-cost.md) before provider work. Saturated exercises remain regression controls.

## Interpreting results

Use the [decision rules](../eval-train/current/decisions.md). Compare matched opportunities and budgets. Keep [detection](../docs/evidence/precision.md) distinct from [candidate acceptance](../docs/evidence/acceptance.md). Neither authorizes inheritance or release. Label live attempts, reanalysis, simulations and scripted controls separately.

[Current results](../project/latest-results.md), [Operator index](../eval-train/current/README.md)
