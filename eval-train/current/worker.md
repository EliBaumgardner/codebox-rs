# What the worker is allowed to see

[workers._docker](../../eval-train/eval_suite/workers.py) builds the container command. It disables networking, drops capabilities, requests no new privileges and mounts a temporary project and logs. The controller supplies a pinned local image. Different study adapters add their own binary and policy mounts.

The solver needs the editable starter, public task and permitted tools. The independent evaluator holds protected cases, reference implementations and grading evidence. A model request reaches its provider through the controller's transport. A successful CLI login on the operator does not give a worker the operator's filesystem.

## Why copy the submission?

A tool can leave a build directory, an unapproved change or a modified checker in its workspace. The grader reconstructs the eligible changes against a clean starter. Inspect `task["editable"]`, protected paths and the resulting diff before interpreting an unexpected `missing_edit` or `violation`.

For the actual decision also inspect [grading and regrade](grading.md), [metered reservations](journal.md) and the [work-order adapter](work-orders.md).

[Campaign tests](../../eval-train/tests/test_campaign.py), [Evaluation index](README.md)
