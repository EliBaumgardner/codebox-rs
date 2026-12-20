# Open engineering issues

Read the entry for the component being changed. Verify it against the current route before treating it as a reproduced fault. P0 means unsafe effects or crashes, P1 means the behavior fails, P2 means a workaround exists and P3 covers maintenance. The [log](../project/history.md) explains how to recover original cases.

For a concrete report, follow [turn policy](../docs/architecture/policy.md), [file effects](../docs/architecture/guards.md) and [delivery checks](../eval-train/current/grading.md) before assigning a cause.

## Delivery and policy

- **P1. Repeated edits.** A worker can keep modifying an already passing artifact until its deadline. Check the public receipt, actual files, independent grade and native closing reply. Keep an example that passes publicly but still requires a correction.
- **P1. Missing edits.** Distinguish an incomplete tool catalog, a read-only classification and a valid work order with no edit. Check both the [CLI host](../eval-train/luna/cli_host.py) and the worker. The installed Luna catalog fix is verified. A text-only response still cannot deliver an edit.
- **P1. Flow coverage.** Audit the project's owed trees, checks and tools through [the flow plugin](../crates/codebox-rig-adapter/src/kernel_flow.rs). A registered tool does not prove that its decision ran.
- **P1. Correcting a held answer.** Confirm that a rewritten response addresses the failed criterion, replaces the held answer and reports any unresolved limit. Check unsupported feasibility claims and substituted outcomes.
- **P1. Research continuity.** Revisit the exact earlier claim when a follow-up changes a list or conclusion. Require observed evidence and an explanation of what changed.
- **P1. Per-turn guard selection.** Verify the active guard list with and without project flows. Keep explicit permission bounds independent of inferred task type.
- **P2. Classification.** Measure clear edit requests and read-only controls together. An edit request routed to read-only can fail without violating permissions.

## Tools and transports

Check [provider behavior](../docs/architecture/providers.md) and [C++ verification](../docs/architecture/cpp.md) against the actual route.

- **P1. Desktop bridge.** Verify reply delivery after failed window operations, off-screen mentions and display recovery. Keep display-dependent checks separate from local transport fixtures.
- **P2. Gemini CLI.** Full-history resend remains a cost concern. Test actual resume support before changing the continuity contract. Use distinct first and subsequent prompts.
- **P2. Attribute macros.** The development parser has a fix. Keep deployment and the canary separate. Test valid Luau attributes alongside malformed source and unrelated macros.
- **P2. Test macros.** Check valid Catch2 declarations alongside adjacent syntax errors in [the native backend](../crates/codebox-cxx/src/native_cxx.rs).
- **P2. Removed definitions.** Bare-name matching can confuse unrelated methods. Include same-name methods on different classes and a true orphan.
- **P2. Style gates.** Verify full project gates and grouping checks on changed lines under the actual profile, including a control that should pass.
- **P3. Public API.** Verify external use before narrowing items used only in tests. Check downstream tools and project consumers.

Record new issues with priority, component, evidence, confidence, remaining work and a discriminating control. Remove resolved entries after verification. Keep historical evidence in Git.
