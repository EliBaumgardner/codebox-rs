# CodeBox system map

A C++ request passes through the terminal or headless CLI, the Rig adapter and project policy. Tools act on a workspace. The evaluator inspects a separate submission. For an end-to-end example, follow [one failed check](../docs/architecture/repair.md).

| Boundary | What crosses it | Where to look |
|---|---|---|
| CLI and daemon | Prompts, session state, cancellation and status | [Front ends](../docs/architecture/fronts.md), [sessions](../docs/architecture/sessions.md) |
| Rig adapter | A turn becomes model requests and tool effects | [Kernel stages](../docs/architecture/kernel.md), [request context](../docs/architecture/context.md) |
| Runtime | A classified request and project decisions select the effective checks | [Policy](../docs/architecture/policy.md), [trees](../docs/architecture/trees.md), [flows](../docs/architecture/flows.md) |
| Workspace | Proposed writes, actual file changes and compiler evidence | [Guards](../docs/architecture/guards.md), [C++](../docs/architecture/cpp.md), [headers](../docs/architecture/headers.md) |
| Transport | Provider calls, tool results and continuation state | [Providers](../docs/architecture/providers.md), [bridge](../docs/architecture/bridge.md) |
| Delivery | A proposed ending becomes a native reply and an auditable record | [Handoff](../docs/architecture/handoff.md), [traces](../docs/architecture/traces.md) |
| Independent evaluation | Frozen cases, verified artifacts, protected outcomes and charges | [Controller](../docs/architecture/evaluator.md), [grading](../eval-train/current/grading.md) |

## Dependency boundary

[The workspace check](../xtask/src/main.rs) fences direct dependencies on Rig's harness, ECS, TUI, tools, basics, cassette and RMCP crates inside `codebox-rig-adapter`. The [runtime](../crates/codebox-runtime/Cargo.toml) also uses `rig-core` and `rig-typesafeai` for decisions. CodeBox composes turn plugins centrally in [add_harness](../crates/codebox-rig-adapter/src/kernel_run.rs).

[All subsystems](../docs/architecture/README.md), [Operator tasks](../docs/operations/README.md), [What is installed](../project/state.md)
