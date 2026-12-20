# Project trees and decision lanes

A project opts in through `harnessFlows.codebox` in the flow configuration. The value identifies the flow. An isolated fixture can select mock evaluation in `.treejev.json`. A configured live flow without its required evaluator stops setup.

[project_paths](../../crates/codebox-runtime/src/flow/project.rs) locates trees and flows. Check `TREEJEV_TREES_DIR` and `TREEJEV_FLOWS_DIR` first. Normal discovery walks ancestors for `tooling/treejev/trees`, `treejev/trees` or the dot directories. By default the flows directory sits beside the trees directory, and its parent holds `config.json`.

| Runtime call | Effect on the kernel |
|---|---|
| `turn_start` | Reads prior values and the previous reply tail. The action may select writes and guardrails, add context or refuse the turn. |
| `before_tool` | Can allow, deny or stop the pending operation. |
| `after_tool` | Attaches context or feedback to a result. |
| `turn_end` | Reviews the proposed reply and can return it for correction. |

[FlowHarness](../../crates/codebox-runtime/src/flow/harness.rs) executes these lanes in process. [FlowPlugin](../../crates/codebox-rig-adapter/src/kernel_flow.rs) holds the affected kernel operation while a decision runs. Reports for the operator travel as notices. The `run_tree` tool is offered when the project exposes agent trees.

For missing checks, compare the turn record's owed checks with executed results. A deferred tree is still outstanding. See [flow integration tests](../../crates/codebox-runtime/tests/flow_harness.rs).

[Policy](policy.md), [Tree evaluation](trees.md), [Map](README.md)
