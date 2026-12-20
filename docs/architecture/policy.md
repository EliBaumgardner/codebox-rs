# How a turn gets permission and tools

The classifier chooses a task mode. Permission determines whether the turn may write. The backend controls which domain tools can be offered. Inspect all three in the recorded policy.

1. [build_harness_config](../../crates/codebox-cli/src/main.rs) reads the profile and applies CLI overrides. Explicit `--mode readonly` or `--mode write` sets the permission override. Without a single prompt or a profile permission, the CLI sets workspace write. Set read-only explicitly for inspection.
2. [HarnessRunner::classify_turn](../../crates/codebox-rig-adapter/src/lib.rs) starts from a heuristic. A configured Jev classifier can refine it. Missing credentials or a classifier error leave a recorded fallback. A named project flow handles the turn decision instead.
3. [decided_policy](../../crates/codebox-rig-adapter/src/flow_gate.rs) uses the flow's write choice when present, then reapplies the explicit profile. A changed permission selects its defaults unless the profile explicitly supplies a guard list. That list replaces the defaults.
4. [SessionPlugin](../../crates/codebox-rig-adapter/src/kernel_session.rs) filters each request. Inspection includes read, list, search, directory changes and claim verification. C++ enables gates and refactoring. Write permission adds edit, write and shell. A conversational turn can initially offer only `load_tools` plus always-offered tools.

A missing tool and a denied call have different causes. Compare the rendered catalog with the worker's actual result. See [session tests](../../crates/codebox-rig-adapter/tests/kernel_session.rs).

[Flows](flows.md), [Write gates](guards.md), [Map](README.md)
