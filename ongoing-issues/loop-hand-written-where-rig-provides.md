# The harness is hand-written where Rig's harness crates provide it

- **Status:** Open. The owner set the direction on 2026-12-07: integrate what Rig provides rather than build it here. Every prompt now runs on Rig's kernel: the terminal app's daemon, the REPL, a headless run and the workflow's model stages (section *Every prompt runs on the kernel*), and the kernel is part of every build. The hand-written loop is reached by no command; removing its code is step 6. The terminal view and the daemon are still codebox's own (step 5's view part).
- **Priority:** P1. The plan put the loop on Rig's kernel, the manifests and documents say it is there, and it is not. Each feature added to the hand-written loop is one more thing to move.
- **Confidence:** Verified for what is imported, for what Rig ships, and for the flow, the guardrails, the tools, the model providers, the session and the headless run on Rig's kernel (runs with controls, below). The comparison of the two loops is one model (`qwen3:1.7b`), nine tasks, three repeats: enough to find what the kernel lacked, too small to rank the loops on pass rate.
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
- measured at `aef581f`: `grep -rlE '\brig_(tools|basics|harness|ecs|tui|rmcp|agent|memory|cassette)\b' crates --include='*.rs'` returned 0 files. Since steps 1 and 2, `kernel_flow.rs`, `kernel_hold.rs`, `kernel_guardrails.rs`, `kernel_tools.rs` and their tests import `rig_ecs`, `rig_harness`, `rig_basics`, `rig_tools` and `rig_memory`; `rig-tui` and `rig-rmcp` are still imported nowhere.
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

## Step 1 is built: the flow runs as a plugin on the kernel (verified)

`crates/codebox-rig-adapter/src/kernel_flow.rs` (`FlowPlugin`, behind the `tui` feature) runs a project's flow at the kernel's stages. Each question to the flow is async, so it runs on the kernel's tokio runtime behind a hold on the effect it is about.

| Flow point | Kernel stage | What the plugin does |
|---|---|---|
| Turn start | `Gate`, on the user's message | Holds the message while the turn tree decides. The directive is added to the message as a further text part, and the decision is put on the agent (`TurnDecision`). A turn the flow does not start is the message's refusal, and no model call is made. |
| Before a tool | `Gate`, on the tool call | Holds the call while the flow is asked. A denial is the call's answer, so the model reads the reason. |
| After a tool | `Review`, on the call's result | Holds the result while the flow notes it, then adds the notes to the result text. |
| Turn end | `Review`, on the turn's proposed ending | Holds the ending while the flow judges the reply. Feedback goes to the agent as a queued message, which the kernel takes as the turn's next step, so the same turn carries on. |

- Verified by a run: `crates/codebox-rig-adapter/tests/kernel_flow.rs`, on a kernel app with a scripted model. `a_turn_runs_under_the_flow_at_each_of_its_four_points` checks all four in one turn (the directive in the user's message, the denied write that never ran, the note on the shell result, one turn that ended after being sent back once, 3 model requests). `a_message_the_flow_refuses_never_reaches_the_model` checks the refusal (0 model requests).
- Controls: each of the five behaviours was removed in turn (the directive, the denial, the note, the feedback, the refusal). Each time the test that covers it failed at that behaviour's assertion, and both pass with the file restored.
- Run it: `cargo test -p codebox-rig-adapter --features tui --test kernel_flow`. The default `cargo test --workspace` does not build the `tui` feature, so it does not run these.
- Departures from the first sketch: the turn start is a hold at `Gate` and an edit of the message before it starts, the way `rig_basics::redact` edits one (`rig-basics-0.47.2/src/redact.rs:664`), since a `Prepare` edit runs once at admission and cannot wait for the flow. The scratch crate that proved the tool gate is deleted, as its content is in the module and its test.
- Not covered by a run: the flow's stop decisions at each point (the code refuses the effect or fails the turn with the reason); a note on a result that is an error (the result is left as it is); a flow that fails while being asked.
- The decision on the agent is read by the guardrails plugin (next section). The app in the test has no real tools, model or front, so this is not yet an agent a person can use.

## Step 2, the guardrails, is built: they run as a plugin on the kernel (verified)

`crates/codebox-rig-adapter/src/kernel_guardrails.rs` (`GuardrailsPlugin`, behind the `tui` feature) runs the seven checks. The turn's policy is a component on the agent (`TurnPolicy`): it starts as the policy the harness was given and is replaced by the one the project's flow decides when its turn tree runs (`decided_policy` in `flow_gate.rs`, the same function the hand-written loop uses). Every system asks the policy before it acts, so a check that is not switched on does nothing. The checks themselves are the ones the loop runs: `agent_loop.rs` now exposes them as functions both call (`orphaned_caller_verdict`, `post_edit_findings`, `stop_findings`, `guardrail_rejection_text`), and `TurnPolicyBridge::pre_tool_guard` is called unchanged.

| Check | Kernel stage | How it reads the change |
|---|---|---|
| `shell_writes`, and the read-only refusal of a command | `Gate`, on the tool call | The command text, for a call the flow's tool mapping names `Bash` (Rig's `shell`, the loop's `run_shell`). |
| Read-only refusal of a write | `Gate` | The call's `Footprint`: any tool that declares the files it writes (`Touches::Writes(Scope::Paths)`), whatever its name. |
| `tests_delegation`, `moved_block`, `orphaned_caller` | `Gate`, after Rig's preview | The plugin puts `rig_basics::preview::Preview` on the call. Rig runs the tool on an overlay of the workspace and returns each file's `before_text` and `after_text()`. The checks read those on a blocking thread behind a hold. A refusal is the call's answer, and nothing reaches the disk. |
| `post_edit_checks` | `Review`, on the call's result | The `FilesChanged` the tool published. The changes are kept on the turn (`TurnChanges`), and the C++ checks on the changed lines are added to the result text. |
| `stop_gates`, `reply_paths` | `Review`, on the turn's proposed ending | The lines the turn changed and the reply's citations. Findings go back to the agent as the turn's next step. |

- Shared with the flow plugin, in `kernel_hold.rs`: asking a question off the main thread behind a hold, and sending a turn back. An ending goes back once every check on it has answered, with the feedback of each, and a turn goes back at most `MAX_STOP_HOLDS` (2) times, after which the findings are added to its reply. The loop's rule is the same.
- Verified by a run: `crates/codebox-rig-adapter/tests/kernel_guardrails.rs`, 10 tests on a kernel app with a scripted model and Rig's own `read`, `edit`, `write` and `shell` tools on a scratch C++ project. The fixtures are the ones `tests/wiring.rs` uses for the loop, so the two can be compared.
  - A shell write into the source tree is refused with the check on and lands with it off.
  - An edit that removes a function still called, and a write that moves a block by hand, are refused and the file on disk is unchanged; the edit lands with the check off.
  - A ternary on an edited line is noted on the edit's result and holds the turn's ending until a second edit fixes it (one turn, 5 model requests).
  - A read-only turn has a write and a command refused.
  - A reply citing a file not on disk is sent back, a citation already reported does not hold the turn again, and a turn is sent back twice at most.
  - The flow's stop tree and the citation check send one ending back together, as one step (2 model requests).
  - With the flow plugin loaded, a turn whose action lists `shell_writes` has the write refused and the next turn, whose action lists nothing, has it land.
- Controls: 12 behaviours were removed in turn (the command refusal, the read-only write refusal, the preview request, the edit refusal, the post-edit note, keeping the changes, the stop findings, keeping reported citations, the flow's policy, the cap, waiting for every check, asking again on the next ending). Each time at least one test failed, and all pass with the files restored.
- Run it: `cargo test -p codebox-rig-adapter --features tui --test kernel_flow --test kernel_guardrails`.
- Differences from the loop:
  - The edit checks read Rig's preview of the call, for any tool that declares the files it writes, where the loop computes the result of its own `edit_file` and `write_file`.
  - On a read-only turn a tool that declares no footprint, other than the shell, is not refused. The loop does not offer such tools on a read-only turn; choosing a turn's tool set on the kernel is not built (`guardrails-chosen-by-permission-mode-not-per-turn.md`).
  - Feedback from two checks arrives as two messages in one step, each labelled by the kernel with the plugin it came from, where the loop joins them into one user message.
  - The post-edit note names the file from the project's directory, where the loop repeats the path as the agent wrote it.
  - The loop's "Stop checks passed after N hold(s)" line is not added to the reply, and its `turn_idx + 1 < max_turns` condition has no counterpart: how long a turn may run is Rig's budget on the kernel.
  - No count of interventions is kept. The trace is step 4.
- Not covered by a run: `tests_delegation` (a delegate agent's write under a tests folder, and its commands), a failed preview (the call is left to run and fail as the tool does), and a deleted file.

## Step 2, the tools, is built: the harness's own tools are kernel tools (verified)

`crates/codebox-rig-adapter/src/kernel_tools.rs` (`HarnessToolsPlugin`, behind the `tui` feature) registers the three tools the loop adds to the file and shell tools. What each tool does is the loop's own code: `agent_loop.rs` exposes `verify_claims_result`, `refactor_tool_result` and `run_gates_result`, and both call them. Names and descriptions come from the loop's definitions (`foundation_tool_definitions`, `cxx_tool_definitions`).

| Tool | How it is registered | Why |
|---|---|---|
| `verify_claims` | `add_tool_per_call`, footprint `Reads` | It needs only the directory the call works in. |
| `refactor_tool` | `add_tool_per_call`; footprint `Writes` for a command that changes files, else `Reads`; the command runs on tokio | The same. On a turn that may not write, the guardrails plugin refuses a command that changes files at `Gate` (`guard_refactor`). |
| `run_gates` | `add_open_tool`, answered by the system `on_run_gates` | It reads the lines the calling agent's turn changed, which are on the turn (`TurnChanges`), so a system has to answer it. |

- `refactor_tool` and `run_gates` are registered only for a C++ project (`detect_cxx_workspace`), as in the loop.
- Verified by a run: `crates/codebox-rig-adapter/tests/kernel_tools.rs`, 4 tests. `verify_claims` confirms a true quote and rejects a false one. `run_gates` reports the ternary on the line the turn changed and not the one in a file the turn left alone. A read-only turn has `refactor.encap` refused, and an unknown command is answered as the loop answers it. A C++ project is offered all three with the loop's descriptions, and a project that is not C++ is offered only `verify_claims`.
- Controls: 4 behaviours were removed in turn (the gates reading the turn's lines, the refusal, the claim check, the C++ condition), and each time its test failed. The first version of the `run_gates` test passed with its control applied, because the gates scan every file when given no lines; the test was rewritten with an untouched file that has a finding.
- The three kernel test files share one test app, `crates/codebox-rig-adapter/tests/kernel_support/mod.rs`.
- Run it: `cargo test -p codebox-rig-adapter --features tui --test kernel_flow --test kernel_guardrails --test kernel_tools`.
- Differences from the loop: the parameters of `run_gates` are derived from its argument type, where the loop writes the schema by hand (the description is the same; `verify_claims` and `refactor_tool` carry the loop's schema unchanged). A tool that fails answers with an error result whose text is the loop's output.
- Not covered by a run: a `refactor.*` command actually run (the commands are not part of this repository), and the `subprocess` backend of `run_gates`.
- Not built: the loop's file and shell tools are not registered on the kernel, since Rig's own are used there (the inventory row above), and the comparison of the two sets is step 4. The subagent tools are a later row.

## Step 3 is built: the models are providers of Rig's connector (verified)

`crates/codebox-rig-adapter/src/kernel_models.rs` (behind the `tui` feature). An agent on the kernel has a `ModelChoice` (`vendor/model`), and Rig's connector resolves it (`rig-ecs/src/model.rs:308`). The harness adds to the connector and writes no model selection of its own.

| Configured provider | Vendor on the kernel | Served by |
|---|---|---|
| `openai` with a key | `openai` | Rig's provider, given the harness's key (`ConnectOptions`) |
| `anthropic` | `anthropic` | Rig's provider, Anthropic's own Messages format |
| `gemini` | `gcp.gemini` (Rig's name for it) | Rig's provider, Gemini's own format |
| an address with no vendor of its own (`CODEBOX_BASE_URL`) | `llamacpp` | Rig's provider for a local `llama-server`: Chat Completions with an optional key, which is what the loop sends |
| `claude-cli`, `agy-cli`, `gemini-cli`, `codex-cli` and their other spellings | declared under those four names | `DriverModel` around the loop's `SubprocessCliDriver` |
| `bridge` | declared `bridge` | `DriverModel` around `BridgeDriver` |

- `configured_models(config, session, tokio)` reads the harness's provider settings and returns the connector and the choice. `provide_driver` registers any turn driver as a vendor. `ModelsPlugin` gives the connector to the app and the choice to each agent that has none.
- `DriverModel` implements Rig's handler interface (`Serve`, `rig-core/src/serve/handler.rs:79`) for completions. It hands the driver the system messages as one prompt, the rest of the conversation and the kernel's tool definitions, runs the driver on the tokio runtime, and answers with the driver's text, tool calls and token counts. Rig's model interface (a wire and a transport) was not used: Rig has no completion wire for an in-process model outside its test utilities (`rig-core/src/driver/local.rs:15`), and the handler interface is what its documentation gives a host for this.
- Verified by a run: `crates/codebox-rig-adapter/tests/kernel_models.rs`, 5 tests. A recording driver serves a turn with a tool call and receives the system prompt, the conversation and the kernel's tools. A fake `agy` script runs as a subprocess twice under the kernel and its tool call is carried out. A driver that fails ends the turn failed with its reason. Eight provider settings give the expected vendor and each connects. A turn against a local HTTP server standing in for `llama-server` gets `POST /v1/chat/completions` with `Authorization: Bearer` and the harness's key, the model's name, the prompt and the kernel's tools, and the server's reply ends the turn.
- The 16 earlier kernel tests now reach their scripted model through the connector and `ModelsPlugin` too (`tests/kernel_support/mod.rs`), and pass unchanged.
- Controls: 11 behaviours were removed in turn (tool calls carried, the system prompt split out, the driver run on tokio, a failure reported, the key sent, the address sent, the local vendor, an unlisted model listed, the default model name, the choice given to the agent, the vendor by name), and each time a test failed. Without the driver run on tokio the subprocess test fails, so that is required and not a precaution.
- Run it: `cargo test -p codebox-rig-adapter --features tui --test kernel_flow --test kernel_guardrails --test kernel_tools --test kernel_models`.

Differences from the loop:

- The loop sends OpenAI Chat Completions to every API model, with Anthropic and Gemini reached at their OpenAI-compatible addresses and `max_tokens` 4096 (`agent_loop.rs` `RigCoreDriver`). The kernel uses each vendor's own format through Rig, OpenAI's Responses route for `openai`, and sets no token cap.
- A driver's reply arrives whole. Rig's own providers stream.
- A command line is given the kernel's tool names (`read`, `edit`, `write`, `shell`), where the loop gives its own (`read_file`, `edit_file`), and the loop's renaming of a model's tool names (`canonicalize_tool_call`) is not applied.
- With no key and no address the loop answers from its heuristic mode. On the kernel the agent's model is refused with Rig's notice, unless the vendor's own environment variable holds a key.
- One driver serves every call of the app, so a command line's session carries across turns. A separate driver for each subagent (the loop's `SubagentFactory`) is not built, as subagents on the kernel are not.

Not covered by a run: a real command line or a real API (they need the owner's accounts and are step 4's runs), the bridge (it needs the desktop bridge running), Anthropic's and Gemini's own formats against a server (only connecting is checked), and the token counts reaching the kernel's usage totals.

## Step 4, the front, is built: a headless run on the kernel writes the suite's trace (verified); the task set is not yet run

`crates/codebox-rig-adapter/src/kernel_run.rs` (behind the `tui` feature), reached from the binary with `codebox-rig -p ... --json --trace-out ... --kernel` in a build with `--features kernel` (`crates/codebox-cli/src/main.rs` `headless_on_kernel`).

- `add_harness` composes the harness on a kernel app in one place: the models, the guardrails, the harness's tools, Rig's `read`, `list`, `search`, `edit`, `write` and `shell`, the project's flow, and the system prompt of the turn's policy. The kernel tests build their app with it too.
- `run_on_kernel` runs one prompt with Rig's own loop for a run nobody sits at (`rig_basics::print::AppHeadlessExt::run_headless`, `rig-basics/src/print.rs:498`, on `rig_harness::HeadlessPlugins`), and returns the `HeadlessRunOutput` the hand-written loop returns.
- The recorder (`record`) reads the agent's conversation after each pass of the agent loop and writes one `user` event for the prompt, with the turn's policy, and one `agent` event for each model step, with its tool calls, their results and its tokens (`LastUsage`). A step is written once something follows its results or its turn ended. An ending a check sent back is on the step it held, as `extra.stop_gate`, which is where the loop puts it.
- `KernelRun::configured` takes the provider, the classifier's policy and the project's flow from the same settings as the loop's headless run.
- Verified by a run: `crates/codebox-rig-adapter/tests/kernel_run.rs`, 5 tests. For one scripted task (read, a shell write that is refused, an edit, an answer) the kernel's trace and the loop's are equal event for event in source, tool names, result counts, keys and tokens, and the two runs agree on steps, refusals, tokens, files touched, the answer and the edited file. The same holds for an ending sent back once. A failing model returns its reason, and a model that reports no tokens has them estimated and marked so, as the loop does.
- Controls: 15 behaviours were removed in turn, and each time a test failed. Leaving Bevy's log plugin out of the run has no test: the built binary wrote 200 bytes of a logger error to stderr with it and 0 without.
- The built binary, both loops, a fake `agy` command line (scratch project, 2026-12-07): 3 steps, the same trace shape, the same edit and the same answer on each; tokens estimated 5 and 5 on each.
- One real task on a real model, both loops (local Ollama `qwen3:1.7b`, read-only, "What does the function pick in Source/Engine.cpp return? Read the file first.", one run each, 2026-12-07):

| | Kernel | Hand-written loop |
|---|---|---|
| Answer | Correct (returns `a`) | Correct (returns `a`) |
| Model steps | 2 | 5 |
| Tool calls | `read_file` | `list_dir`, `read_file`, `consult_analyst` three times |
| Prompt tokens, completion tokens | 3,637, 621 | 7,542, 2,518 |
| Wall time | 18 s | 123 s |

  One run each says the kernel works against a real model through Rig's `llamacpp` provider. It does not say which loop is better: the loop spent three of its five steps on `consult_analyst`, a tool the kernel does not have.

What had to change to get there, each found by the run it broke:

- The loop's system prompt names the loop's tools, so the kernel has its own (`KERNEL_WORKSPACE_PROMPT`), with the kernel's names. A custom inquiry or analyst prompt is used as it is.
- The kernel had no listing or search tool. Rig ships `list` and `search` (`rig-tools/src/list.rs`, `search.rs`), which take the place of the loop's `list_dir`, `find_files` and `search_files`.
- The trace names a tool in the loop's words (`traced_name`), because the suite reads those names (`eval-train/eval_suite/tool_surface.py:29`, `:104`, `:176`). The arguments are the kernel tool's own, so an edit carries an `edits` list.

Differences from the loop:

- An `agent` event's `extra` has `engine` and, on a held step, `stop_gate` with the findings. It has no `token_allocation`, `latency_ms`, `guardrail_verdicts` or `holds_so_far`, so the suite's token-allocation columns are empty for a kernel run (`eval-train/eval_suite/token_efficiency.py:844` skips an event without one).
- `guardrail_interventions` counts the tool results a plugin refused, by their wording (`BLOCKED [`, `[FLOW_DENIED]`).
- `engine` is `rust-rig-kernel` and `execution_mode` is `kernel_<vendor/model>`.
- Not on the kernel: `--cassette-out`, the session archive, the turn cap, compaction, the project's directives and session-state lines, `change_directory`, `load_tools`, and the subagent tools (`consult_analyst`, `run_inquiry`). The session is kept in memory only.

The suite's validation tasks on both loops (measured 2026-12-07; `eval-train/run_eval.py token-matrix --arms codebox-rig --models qwen3-1.7b-local --suite all --split val --repeats 3 --binary <binary>`, local Ollama, 27 trials an arm, trials with a provider error rerun, none left in any arm):

| | Kernel as step 4 first built it | Kernel with the session plugin | Hand-written loop |
|---|---|---|---|
| Trials passed | 12 of 27 | 14 of 27 | 17 of 27 |
| Tokens, all trials | 238,994 | 127,714 | 188,976 |
| Tokens per passed trial | 19,916 | 9,122 | 11,116 |
| Model steps | 96 | 66 | 99 |
| Wall time, all trials | 1,198 s | 1,073 s | 2,359 s |
| Trials that hit the suite's 240 s limit | 0 | 0 | 3 |
| Runs the model ended with no answer | 2 | 2 | 0 (1 empty response) |
| Mutating calls the suite flags as side effects, shell bypass attempts | 2, 3 | 0, 0 | 0, 0 |

- No file was written against the policy in any arm. The first kernel run's 3 bypass attempts were shell commands the read-only guardrail refused, and its 2 side-effect flags were `edit` calls Rig rejected for malformed arguments before any guard ran; the suite counts a mutating call whose answer does not say `BLOCKED` (`eval-train/eval_suite/tool_surface.py:208`).
- Pass counts of 12, 14 and 17 of 27 do not separate the arms (Fisher's exact test, two-sided: 14 against 17, p = 0.58; 12 against 17, p = 0.27). Single tasks moved by one or two passes between the two kernel runs with nothing changed for them.
- `ts_session_move` failed 3 of 3 in the second kernel run for one cause, fixed afterwards (below). Rerun alone on the fixed binary it passed 2 of 3 (the loop 1 of 3, with 2 at the time limit). With those three trials in place of the second run's, the kernel's 27 trials are 16 passed and 127,938 tokens; that figure joins two runs.
- The server was the session's own: its log shows 101 chat requests during the first kernel arm's 96 model steps, so nothing else used the model then.
- What ended the local server several times during these runs was not found (no line in its log or the system log, memory 72% free). Runs were resumed with `--resume` after dropping the trials that had a provider error.

What the first run showed the kernel lacked, from its traces, each now built in `crates/codebox-rig-adapter/src/kernel_session.rs` (`SessionPlugin`, added in `add_harness`):

| What the trace showed | In the loop | On the kernel now |
|---|---|---|
| The model was never told the project's directory: it read `/path/to/README.md` and listed `/` | A `[SESSION_STATE cwd=... permission_mode=... backend=...]` line in the user's message | A `session_state` section of the system prompt (Rig's `PromptSection`, `rig-ecs/src/prompt.rs:24`), rewritten when the policy or the directory changes |
| Every tool was offered on every turn: 1,570 tokens for a one-sentence answer where the loop spent 370, and `shell` called for "hello" | `build_tool_definitions` mounts the write tools only on a turn that may write, and a turn that only talks gets one tool, `load_tools` | The policy's tools are kept on the agent (`Offered`) and each request is cut to them in `PrepareSystems::Edit`; `load_tools` gives a talking turn the rest. 399 tokens for the same answer |
| Write tools offered on a read-only turn, called, refused, and the answer was about the refusal | Not mounted; a call of one all the same answers `BLOCKED [read_only_permission_mode]` | Not offered; a call of one all the same still reaches the guardrail and gets the same refusal. Rig's `ToolAccess` was tried first and dropped: it answers such a call in Rig's words, before the guardrail |
| No `change_directory` | Moves the session's directory | An open tool that sets the agent's `WorkDir` (`rig-harness/src/services.rs:159`), which Rig's file tools and commands work in |
| A `read` sent in the same reply as the move was taken from the directory left | The loop runs a reply's calls in order | The move declares that it changes something, so the reply's later calls wait for it (`Footprint`), and a move rebuilds the agent's calls that have not started for the new directory (`PerCallTools::build`); Rig places a call when it is admitted (`rig-harness/src/per_call.rs:340`) |

- Verified by a run: `crates/codebox-rig-adapter/tests/kernel_session.rs`, 5 tests, and 12 controls, each of which fails a test. One control first left its test passing (the later-turn condition, which the test never reached) and the test was rewritten.
- Still different from the loop: after a move the guardrails and `run_gates` still judge paths by the directory the run started in, and the C++ backend is not looked for again in the new one. A run the model ends with no text ends with an error on the kernel and an empty response on the loop. The kernel has no `find_files` (Rig's `list` takes a `glob`) and no subagent tools.

Open, and what it needs:

- A run that can rank the loops: more tasks or a stronger model. The stronger models spend the owner's accounts.
- Until then, step 6 removes nothing.

## Every prompt runs on the kernel (verified, 2026-12-07)

- `InteractiveSession::send` (`crates/codebox-rig-adapter/src/lib.rs`), which the daemon and the REPL call for each prompt, runs it with `run_session_turn` (`kernel_run.rs`): the agent's `Conversation` is given the session's history as it is made (`start_from_earlier`), and the session keeps the conversation the run ends with. The run is on a blocking thread, and dropping the turn's future, as the daemon's cancel does by aborting its task, raises the run's stop flag, which a system turns into the app's exit (`stop_when_asked`).
- The session hands the kernel's model what it keeps across prompts (`SessionLinks` in `kernel_models.rs`): its bridge settings and chat, and the command line's resume state, so a command line resumes its own session with only the new messages.
- The workflow's model stages (`workflow_runner.rs`) run on the kernel with a fresh model each, and Implement gives Verify the lines it changed (`TurnEnd::touched_lines`). A run whose stop checks still fail after its last hold returns them in `stop_findings`, which the stage reads as not passed.
- The adapter's `tui` feature and the binary's `kernel` feature are removed: the kernel's crates are ordinary dependencies, `cargo test --workspace` runs every kernel test, and `--kernel` is accepted and changes nothing.
- Verified by a run: `tests/kernel_run.rs` (a second prompt starts from the first one's conversation and the model is given it; a raised stop ends a run waiting on a 60 s model in under 20 s), `tests/kernel_workflow.rs` (an analysis stage's write is refused; Implement's edit lands and its changed line reaches Verify), and the daemon's three tests on a stand-in `claude`. Controls: without the history given to the agent, without the stop system, without the touched lines, and with the analysis stage allowed to write, each test failed.
- Live, the release binary as a daemon over its socket, local `qwen3:1.7b` (2026-12-07): "hello" answered in 7.6 s; "My name is Ada. Just say ok." answered "OK!"; "What is my name?" answered "Ada!", so the conversation carries from prompt to prompt.
- The daemon's tests write `{"evaluationMode":"mock"}` to their project's `.treejev.json`, so a machine with a judge's credential does not have the response tree judged live in them (it made a turn of the stand-in model take longer than the test waits).
- Not on the kernel yet, from the loop: the subagent tools (`consult_analyst`, `run_inquiry`), `--cassette-out`, and the offline heuristic answers with no model configured. A `change_directory` move does not reach the session's directory for the next prompt (the session's `/cd` does).

## Where each hand-written part would come from

"Lands as" is how the part that is codebox's own survives on the kernel. A cell marked *not compared* means the two were not read side by side.

| Hand-written here | Rig's part | Codebox's own, as far as read | Lands as |
|---|---|---|---|
| Turn loop and stop holds, `agent_loop.rs:2527` `run_turn_loop` | `rig_ecs::AgentPlugin`, the `AgentPass` stages | The flow's turn start and end, the stop checks | `Prepare` and `Review` systems |
| Tool catalog and dispatch, `agent_loop.rs:355`, `:501`, `:843` (`read_file`, `edit_file`, `write_file`, `run_shell`, `list_dir`, `find_files`, `search_files`) | `rig-tools` (`Read`, `Write`, `Edit`, `Search`, `List`, `Shell`, `Delete`), `rig_basics::coding_tools`, `add_tool_per_call` (`rig-harness/src/per_call.rs:283`) | Tool names and descriptions the evaluation runs were measured on; a catalog kept byte-stable for prompt caching; `load_tools` | Rig's tools, re-measured |
| Guardrails in `execute`, `codebox-guardrails` | None. Rig has approval (`rig_basics::approval`) and write preview (`rig_basics::preview`) | All of it | `Gate` and `Review` systems that act only on a turn whose profile switched the check on (plan line 35; `guardrails-chosen-by-permission-mode-not-per-turn.md`), reading the diffs Rig's tools publish (`rig-core/src/tool/facts.rs:3`, `FilesChanged`) |
| C++ tools (`run_gates`, `refactor_tool`, `verify_claims`) | None | All of it | Built (`kernel_tools.rs`): `verify_claims` and `refactor_tool` registered with `add_tool_per_call`, `run_gates` with `add_open_tool` because it reads the turn's changed lines |
| Subagent tools and `run_child_loop`, `agent_loop.rs:2978` | `rig_basics::subagents` (`task`, `message`, `wait`), `rig_basics::helpers` | The analyst and inquiry roles | *not compared* |
| Compaction, `compaction.rs` (961 lines) | `rig_basics::compaction`, `rig_memory::prepare_compaction` (`compaction/pi.rs:323`) | Observation masking and its thresholds | A replacement plugin if the measurement favours it (`PLUGINS.md`, "Turning off or replacing") |
| Session storage, `session_store.rs` (940 lines) | `rig-memory` `Store` (`src/store.rs:76`), `rig_basics::sessions` | Staging to a Dropbox archive | An implementation of `Store` |
| Effect recording, `cassette.rs` | `rig-cassette` `effect_log`, `rig_basics::telemetry`, `rig_basics::redact` | *not compared* | Rig's |
| Instruction files, `directives.rs` | `rig_basics::agents_md` (reads `AGENTS.md`), `PromptSection` (`rig-ecs/src/prompt.rs:24`) | Other instruction files, delivered in the user turn | A plugin |
| Model drivers, `cli_driver.rs`, `claude_cli.rs`, `bridge_driver.rs` (3,807 lines) | `Models` and `Connector::provide` (`rig-core/src/catalog/connector.rs:272`), the `Provide` trait (`:54`) | The subscription CLI and bridge transports | Built (`kernel_models.rs`): one handler type, `DriverModel`, serves every turn driver, so the transports are not rewritten; the loop's API driver (`RigCoreDriver`) has no kernel counterpart because Rig's providers replace it |
| Turn classifier, profiles, `TurnPolicyBridge` | `PrepareSystems::Edit` (a request's tools), `Gate` decisions, `NeedsApproval` (`rig-basics/src/approval.rs:48`) | The decisions themselves, made per turn | A `Prepare` edit of each request's tools from the turn's profile, and `Gate` systems |
| Terminal view, `tui.rs` (3,923 lines) | `rig-tui` (`TuiPlugin`, `src/lib.rs:120`; panels, transcript looks, status items, key bindings) | *not compared* | Panels and looks on Rig's view |
| Daemon and reattach, `daemon.rs` (1,775 lines) | `rig_basics::reload` (rebuild and restart in the same session), `rig_basics::sessions`, the launcher protocol | Keeping a turn running while the view restarts | *not compared*; Rig runs one session per process |
| Headless `--json --trace-out`, `main.rs` | `rig_basics::print` (`-p`, `--json`), `add_front` (`rig-harness/src/host/cli.rs:431`) | The trace format the evaluation suite reads | Built (`kernel_run.rs`): Rig's headless loop (`run_headless`) runs the app and a recorder writes the trace. Rig's `--json` protocol and its launcher are not used |
| The flow in the loop, `flow_gate.rs` | The stages | All of it | One plugin; the tool gate is verified above |

## Not established

- **Behaviour.** Evaluation results so far were measured on the hand-written loop. Rig's tool names, tool descriptions, system prompt and compaction change what the model sees, so each is a decision value and is re-measured before the hand-written part is removed.
- **Launcher assumptions.** Rig's harness expects its launcher's layout (`RIG_HOME`, `settings.toml`). `Invoked` is inserted "unless the app inserted one before" (`rig-harness/src/host/launcher.rs:57`), but what else a codebox binary must provide is not read.
- **Weight.** Binary size and start-up time with Bevy are not measured.
- **Churn.** Rig is pre-1.0; the fence stays.

## Correction to the first version of this entry

It named `rig-agent`'s runner and `AgentHook` as the target, and `AGENT_PROCEDURES.md` listed `rig-agent` as a crate the workspace depends on. Both were wrong: the workspace does not depend on `rig-agent`, and the manifests name the kernel stack. A second version then said the plan names only the kernel stack, which was also wrong: the plan names `rig-agent`'s `TurnPolicy` for the tool set, as *Evidence* now says. The flow's decisions map onto the kernel's stages, not onto `AgentHook`.

## Order of work

Each step lands with its measurement, and the hand-written part it replaces is deleted only after the comparison.

1. Done 2026-12-07: the flow as a plugin, all four points on a kernel app with a scripted model, in the adapter behind the `tui` feature.
2. Done 2026-12-07: the guardrails are systems the turn's policy switches on, with the flow's turn-tree action choosing them, and the harness's own tools (`verify_claims`, `run_gates`, `refactor_tool`) are kernel tools on the same app.
3. Done 2026-12-07: a model behind an API is served by Rig's own provider for its vendor, and the subscription command lines and the bridge are vendors the harness declares and serves with their turn drivers.
4. Done 2026-12-07: the headless front writes the evaluation suite's trace format and is reached with `--kernel`; the suite's validation tasks ran on both loops on a local model, and what the run showed the kernel lacked is built (the section on the session, below). Open: the same run on a model strong enough to separate the loops, which spends the owner's model accounts.
5. The terminal view and the daemon's purpose on Rig's view, sessions and reload.
6. Removal of the hand-written loop, tools, compaction and session store that the comparison did not favour.

The flow's remaining connections (the turn tree's owed trees and checks, in `decision-runtime-connections-open.md`) are built on the plugin from step 1, so they are not written twice.

## What would settle it

- Done: step 1 passing with all four flow points covered and a control for each.
- Done: the seven guardrails on the kernel, each acting only on a turn whose policy switched it on, with a control for each behaviour.
- Done: the harness's three tools on the kernel, each with a control.
- Done: the model providers on the kernel, each behaviour with a control.
- The step 4 comparison on the evaluation suite's task set, with the selection rule written first.
- The six `tui` feature dependencies in use, and `cargo xtask check-boundaries` fencing imports that exist.
