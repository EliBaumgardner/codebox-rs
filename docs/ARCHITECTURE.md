# How CodeBox runs a turn

CodeBox is a Rust harness for engineering work in existing C++ repositories. It controls the agent loop, workspace, permissions, checks and handoff. A model proposes actions. The worker enforces them. The evaluator runs separately.

## Runtime boundaries

| Component | Responsibility | Entry point |
|---|---|---|
| CLI | Project, provider and permission selection, terminal sessions, headless JSON and workflow commands | [main.rs](../crates/codebox-cli/src/main.rs) |
| Rig adapter | The only crate that connects Rig dependencies to CodeBox. Composes the kernel plugins and runs turns | [kernel_run.rs](../crates/codebox-rig-adapter/src/kernel_run.rs), `add_harness` |
| Runtime | Turn profiles, decision trees, flows, ledger and multi-stage workflows | [runtime source](../crates/codebox-runtime/src/) |
| C++ backend | Native parsing, symbol lookup, checks and integration with project tools | [C++ source](../crates/codebox-cxx/src/) |
| Guardrails | Model-independent rules for edits and shell effects | [guardrail source](../crates/codebox-guardrails/src/) |
| Desktop bridge | Local reply transport between a desktop agent and the harness | [bridge driver](../crates/codebox-rig-adapter/src/bridge_driver.rs) and [reply tool](../crates/codebox-bridge-mcp/) |

Run `cargo xtask check-boundaries` to verify the Rig dependency boundary. See [engineering procedures](../AGENT_PROCEDURES.md) before changing kernel stages.

## Execution order

1. Resolve project instructions, turn policy, available tools and the provider. The selected permission mode limits what a profile can allow. A project flow can add decisions at prompt, tool and turn boundaries.
2. Prepare the outgoing request. [Situation rules](../crates/codebox-rig-adapter/src/kernel_situation.rs) read tool calls and results to add a message after the relevant event. The parent registers the same system with no rule text. Request fitting and optional duplicate-read references operate on the outgoing view.
3. The provider returns a reply or a tool request. Rig routes calls through the gate. Permission, shell and edit checks must run before a prohibited effect. After a change, post-edit feedback precedes the header check. New observations can trigger another step.
4. Verification and response checks can hold a proposed answer. Inspect the native handoff and files on disk. A public example passing cannot certify all requirements.
5. Sessions and traces preserve the execution record. The independent evaluator checks workspace changes, grades, handoff and resource receipts before making a comparison.

## Provider boundaries

[Model selection](../crates/codebox-rig-adapter/src/kernel_models.rs) connects APIs through Rig and subscription CLIs or the bridge through turn drivers. Claude CLI supports native tools through a loopback server. CLI continuity and cache behavior depend on the backend. A custom OpenAI-compatible endpoint uses the local HTTP backend. The PC launcher selects `coder` by default.

[Session caching](../crates/codebox-rig-adapter/src/kernel_cache.rs) applies to API requests. Local continuation and some deadline and editing behavior are specific to the configured `openai` / `coder` route. Verify support on each intended route before generalizing. [Route evidence](../eval-train/current/objectives.md#route-capability-matrix) distinguishes scripted controls from live measurements.

## Evaluation boundary

[Workers](../eval-train/eval_suite/workers.py) run isolated assignments. [Call records](../eval-train/callrecord.py) represent CLI and kernel calls. [Reach](../eval-train/reach.py) can replay an unchanged prefix and locate divergence. [Completion](../eval-train/luna/completion.py) separates a functional grade and verified delivery. The [controller](../eval-train/rrsi/controller.py) owns comparisons and eligibility. The [installer](../eval-train/promotion/install.py) checks signed releases separately. See [current identities](../project/state.md) before assuming any checkout matches a running executable.
