# The harness is hand-written where Rig's harness crates provide it

- **Status:** Open. The owner set the direction on 2026-12-07: integrate what Rig provides rather than build it here. Investigated the same day; nothing has moved onto Rig yet.
- **Priority:** P1. The plan put the loop on Rig's kernel, the manifests and documents say it is there, and it is not. Each feature added to the hand-written loop is one more thing to move.
- **Confidence:** Verified for what is imported, for what Rig ships and for the flow's tool gate running as a Rig plugin (a run, below). Traced, not run, for the other three flow points. Not measured: behaviour of the agent on Rig's tools and prompt, binary size, start-up time.
- **Found:** 2026-12-07 at `c149f0d`; re-read and extended 2026-12-07 at `475003e`, Rig 0.47.2; checked against the plan 2026-12-07 at `aef581f` after the owner's correction that guardrails are applied per turn.
- **Related:** the plan, [`../docs/archive/IMPLEMENTATION_PLAN_COMPLETED.md`](../docs/archive/IMPLEMENTATION_PLAN_COMPLETED.md); [`guardrails-chosen-by-permission-mode-not-per-turn.md`](guardrails-chosen-by-permission-mode-not-per-turn.md); [`decision-runtime-connections-open.md`](decision-runtime-connections-open.md); *Framework first* in [`../AGENT_PROCEDURES.md`](../AGENT_PROCEDURES.md).

## What happens

The migration plan puts the execution mechanism on Rig's coding-agent kernel. The workspace declares those crates and fences them, and no source file uses them. The loop, the tools, compaction, session storage, the terminal view and the daemon are written by hand: 19,031 lines in `crates/codebox-rig-adapter/src` and `crates/codebox-cli/src`.

Rig 0.47.2 ships a whole coding-agent harness built from plugins on a public plugin API, with a documented stage for each thing this harness does to a turn.

## Evidence

**The plan.**
- `docs/visual-aids/architecture-overview.md:11`, quote: "Runs the Bevy-plugin coding loop (`rig-ecs`, `rig-harness`, `rig-tools`, `rig-basics`, `rig-tui`)".
- `docs/archive/IMPLEMENTATION_PLAN_COMPLETED.md:24`, quote: "Wraps `rig-core`, `rig-agent`, `rig-harness`, `rig-ecs`, `rig-tools`, `rig-basics`, `rig-tui`, `rig-cassette`, and `rig-rmcp`."
- The same file, line 60, quote: "wired into pre-tool Bevy hook".
- The same file, line 35: the policy's `TurnProfile` carries `tool_tier` and `active_guardrails`, and "guardrails and lazy `clangd` still toggle per turn". The mechanism enforces what the policy chose for the turn; it does not run every check on every turn.

**What codebox-rs uses.**
- `crates/codebox-rig-adapter/Cargo.toml:11`, quote: `tui = ["dep:rig-ecs", "dep:rig-harness", "dep:rig-tools", "dep:rig-basics", "dep:rig-tui", "dep:rig-rmcp"]`.
- measured: `grep -rlE '\brig_(tools|basics|harness|ecs|tui|rmcp|agent|memory|cassette)\b' crates --include='*.rs'` returns 0 files.
- measured: 13 files name `rig_core` (message and tool-definition types, one provider) and 2 name `rig_typesafeai`.
- `xtask/src/main.rs:5-11` fences `rig-harness`, `rig-ecs`, `rig-tui`, `rig-tools` and `rig-basics` inside the adapter. With no import anywhere, `cargo xtask check-boundaries` passes without checking anything that exists.
- measured: `cargo build -p codebox-rig-adapter --features tui` succeeds (1m 09s, 245 crates compiled), so the declared set builds on this toolchain.

**What Rig ships.** Read in `~/.cargo/registry/src/*/` at 0.47.2. The guide is `rig-harness-0.47.2/PLUGINS.md` (361 lines).
- `PLUGINS.md:6-7`, quote: "Its tools, commands, subagents, compaction, sessions and terminal view are plugins built on the same public API".
- Two runtimes exist. `rig-agent` is "Rig's classic agent runtime" (`rig-agent-0.47.2/src/lib.rs:13`), a runner with `AgentHook` (`src/agent/hook.rs:902`) and `TurnPolicy` (`src/run/policy.rs:100`). The coding-agent stack is `rig-ecs`, then `rig-harness`, then `rig-basics` and `rig-tui`. `rig-ecs` depends on `rig-core` and `rig-memory` only, and `rig-agent` is in neither this workspace's manifests nor its `Cargo.lock` (measured: 0 matches in each). The manifests name the kernel stack. The plan names both: it lists `rig-agent` among the wrapped crates and gives `rig-agent`'s `TurnPolicy` the job of enforcing a turn's tool set (plan lines 24-25). measured: `grep -rl TurnPolicy` over the sources of `rig-ecs`, `rig-harness`, `rig-basics` and `rig-core` returns 0 files, so that type exists only in the runner the workspace does not depend on. The kernel's place for a turn's tool set is an edit of the request's tools in `PrepareSystems::Edit` (`rig-ecs-0.47.2/src/stage.rs:177-180`). Not read: whether `rig-agent`'s `TurnPolicy` can be used beside the kernel.
- The kernel moves every model call, tool call and message through stages, and a plugin steps in with an ordinary system (`rig-ecs-0.47.2/src/stage.rs:119`, `enum Stage`):
  - `Prepare`: edit a request as it is admitted (`PrepareSystems`, `stage.rs:169`).
  - `Gate`: hold, refuse or answer what is about to start (`Decision::decide`, `stage.rs:419`; `HoldOf`, `stage.rs:485`).
  - `Review`: edit a result in place, or a turn's proposed ending (`ReviewSystems`, `stage.rs:197`; `TurnOutcome`, `src/agent.rs:903`).
- Work off the main thread is a `Running` task that ends as a `Done` component (`src/tasks.rs:93`, `:215`), and the harness keeps a tokio runtime for plugins (`rig-harness-0.47.2/src/services.rs:222`, `TokioRuntime`).
- An inquiry worker's inventory of the same crates (2026-12-07, kept in the session scratchpad, not in the repository) lists the exported plugins: 2 in `rig-ecs`, 13 and 2 plugin groups in `rig-harness`, 35 in `rig-basics`, 8 in `rig-tui`. 14 of them were checked against the source at the lines it gave and all 14 hold; the counts themselves are the worker's and are not re-measured.

## The flow's tool gate runs as a Rig plugin (verified)

A scratch crate, kept in `docs/spikes/rig-flow-gate/` (ignored), builds a kernel app with a scripted model. The model asks for `write_file` then `read_file`. A `Gate` system holds each call, runs `FlowHarness::before_tool` on tokio, and turns the gate tree's verdict into the call's decision.

- Result: the test passes. The write never runs, the read runs once, the model receives `[FLOW_DENIED] no writes with Write`, and the turn ends answered.
- Control: with the system that applies the verdict removed, the test fails with "the denied write never ran", left 1, right 0.
- Run it: `cd docs/spikes/rig-flow-gate && CARGO_TARGET_DIR=../../../target cargo test --offline`.

## Where each hand-written part would come from

"Lands as" is how the part that is codebox's own survives on the kernel. A cell marked *not compared* means the two were not read side by side.

| Hand-written here | Rig's part | Codebox's own, as far as read | Lands as |
|---|---|---|---|
| Turn loop and stop holds, `agent_loop.rs:2527` `run_turn_loop` | `rig_ecs::AgentPlugin`, the `AgentPass` stages | The flow's turn start and end, the stop checks | `Prepare` and `Review` systems |
| Tool catalog and dispatch, `agent_loop.rs:355`, `:501`, `:843` (`read_file`, `edit_file`, `write_file`, `run_shell`, `list_dir`, `find_files`, `search_files`) | `rig-tools` (`Read`, `Write`, `Edit`, `Search`, `List`, `Shell`, `Delete`), `rig_basics::coding_tools`, `add_tool_per_call` (`rig-harness/src/per_call.rs:283`) | Tool names and descriptions the evaluation runs were measured on; a catalog kept byte-stable for prompt caching; `load_tools` | Rig's tools, re-measured |
| Guardrails in `execute`, `codebox-guardrails` | None. Rig has approval (`rig_basics::approval`) and write preview (`rig_basics::preview`) | All of it | `Gate` and `Review` systems that act only on a turn whose profile switched the check on (plan line 35; `guardrails-chosen-by-permission-mode-not-per-turn.md`), reading the diffs Rig's tools publish (`rig-core/src/tool/facts.rs:3`, `FilesChanged`) |
| C++ tools (`run_gates`, `refactor_tool`, `verify_claims`) | None | All of it | Tools registered with `add_tool_per_call` |
| Subagent tools and `run_child_loop`, `agent_loop.rs:2978` | `rig_basics::subagents` (`task`, `message`, `wait`), `rig_basics::helpers` | The analyst and inquiry roles | *not compared* |
| Compaction, `compaction.rs` (961 lines) | `rig_basics::compaction`, `rig_memory::prepare_compaction` (`compaction/pi.rs:323`) | Observation masking and its thresholds | A replacement plugin if the measurement favours it (`PLUGINS.md`, "Turning off or replacing") |
| Session storage, `session_store.rs` (940 lines) | `rig-memory` `Store` (`src/store.rs:76`), `rig_basics::sessions` | Staging to a Dropbox archive | An implementation of `Store` |
| Effect recording, `cassette.rs` | `rig-cassette` `effect_log`, `rig_basics::telemetry`, `rig_basics::redact` | *not compared* | Rig's |
| Instruction files, `directives.rs` | `rig_basics::agents_md` (reads `AGENTS.md`), `PromptSection` (`rig-ecs/src/prompt.rs:24`) | Other instruction files, delivered in the user turn | A plugin |
| Model drivers, `cli_driver.rs`, `claude_cli.rs`, `bridge_driver.rs` (3,807 lines) | `Models` and `Connector::provide` (`rig-core/src/catalog/connector.rs:272`), the `Provide` trait (`:54`) | The subscription CLI and bridge transports | One `Provide` each |
| Turn classifier, profiles, `TurnPolicyBridge` | `PrepareSystems::Edit` (a request's tools), `Gate` decisions, `NeedsApproval` (`rig-basics/src/approval.rs:48`) | The decisions themselves, made per turn | A `Prepare` edit of each request's tools from the turn's profile, and `Gate` systems |
| Terminal view, `tui.rs` (3,923 lines) | `rig-tui` (`TuiPlugin`, `src/lib.rs:120`; panels, transcript looks, status items, key bindings) | *not compared* | Panels and looks on Rig's view |
| Daemon and reattach, `daemon.rs` (1,775 lines) | `rig_basics::reload` (rebuild and restart in the same session), `rig_basics::sessions`, the launcher protocol | Keeping a turn running while the view restarts | *not compared*; Rig runs one session per process |
| Headless `--json --trace-out`, `main.rs` | `rig_basics::print` (`-p`, `--json`), `add_front` (`rig-harness/src/host/cli.rs:431`) | The trace format the evaluation suite reads | A front or recorder writing that format |
| The flow in the loop, `flow_gate.rs` | The stages | All of it | One plugin; the tool gate is verified above |

## Not established

- **Three flow points.** Turn start (a `Prepare` system on the incoming message or the model request), after a tool (a `Review` edit of the result) and turn end (holding or carrying on a `TurnOutcome`) are traced in Rig's docs and not run.
- **Behaviour.** Evaluation results so far were measured on the hand-written loop. Rig's tool names, tool descriptions, system prompt and compaction change what the model sees, so each is a decision value and is re-measured before the hand-written part is removed.
- **Launcher assumptions.** Rig's harness expects its launcher's layout (`RIG_HOME`, `settings.toml`). `Invoked` is inserted "unless the app inserted one before" (`rig-harness/src/host/launcher.rs:57`), but what else a codebox binary must provide is not read.
- **Weight.** Binary size and start-up time with Bevy are not measured.
- **Churn.** Rig is pre-1.0; the fence stays.

## Correction to the first version of this entry

It named `rig-agent`'s runner and `AgentHook` as the target, and `AGENT_PROCEDURES.md` listed `rig-agent` as a crate the workspace depends on. Both were wrong: the workspace does not depend on `rig-agent`, and the manifests name the kernel stack. A second version then said the plan names only the kernel stack, which was also wrong: the plan names `rig-agent`'s `TurnPolicy` for the tool set, as *Evidence* now says. The flow's decisions map onto the kernel's stages, not onto `AgentHook`.

## Order of work

Each step lands with its measurement, and the hand-written part it replaces is deleted only after the comparison.

1. The flow as a plugin: all four points on a kernel app with a scripted model, in the adapter behind the `tui` feature.
2. Guardrails as systems the turn's profile switches on, with the flow's turn-tree action choosing them, and the C++ tools as plugins on the same app.
3. The model drivers as providers.
4. A headless front that writes the evaluation suite's trace format, then the same task set run on both loops.
5. The terminal view and the daemon's purpose on Rig's view, sessions and reload.
6. Removal of the hand-written loop, tools, compaction and session store that the comparison did not favour.

The flow's remaining connections (the turn tree's owed trees and checks, in `decision-runtime-connections-open.md`) are built on the plugin from step 1, so they are not written twice.

## What would settle it

- Step 1 passing with the three untested flow points covered and a mutation check for each.
- The step 4 comparison on the evaluation suite's task set, with the selection rule written first.
- The six `tui` feature dependencies in use, and `cargo xtask check-boundaries` fencing imports that exist.
