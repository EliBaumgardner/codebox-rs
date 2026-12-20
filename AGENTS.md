# Working on CodeBox

Start at [project/README.md](project/README.md). CodeBox serves C++ engineers working in existing repositories.

## What to read

- For an implementation change, inspect the relevant [architecture](docs/ARCHITECTURE.md), [procedures](AGENT_PROCEDURES.md), current code and applicable [open issue](ongoing-issues/README.md).
- For evaluation, promotion or project direction, read the six current sources listed in [project/current.json](project/current.json). Run `python3 -B scripts/evaluation-context.py --check` without an ID. Verify actual deployment and resolve alerts before using a result.
- Use historical material only to investigate a specific discrepancy, reproduce a named study or recover a missing decision. Check its scope and supersession. The [log](project/history.md) describes retrieval. Historical plans and conversations do not set current policy.

## Engineering rules

Respect the owner's objective and corrections across turns. Reproduce the problem and investigate competing explanations before choosing a remedy. Use original research and contrary evidence for new hypotheses. Reuse valid evidence and repeat only affected checks. A failed design stops its promotion. Continue improving the implementation within scope.

Keep the harness model-agnostic. Isolate provider behavior behind adapters. Record calls consistently and measure fresh input, cached input, output and elapsed time separately. Provide a fallback for unavailable capabilities or state the limit.

The active checkout is `codebox@llm-server:~/src/codebox-rs`. The Mac copy is for recovery. Check Git status and preserve unrelated changes. Do not infer installation from a commit. Keep evaluator evidence, private tasks, signing authority and credentials outside solver access.

## Evidence and releases

Separate detection, independent acceptance, inheritance and release. Keep the original conditions, uncertainty, safety checks and cost with each result. Use the [evaluation method](docs/EVALUATION_METHODOLOGY.md) and [promotion procedure](eval-train/current/promotion.md). Live search and release require separate authorization.

Record evaluation decisions and results on the PC using the [update procedure](project/README.md#updating-the-record). Keep current context concise. Run both record checks before reporting.
