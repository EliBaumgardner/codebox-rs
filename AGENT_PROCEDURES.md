# Agent procedures

How an agent works in this repository. *Documents* says what each document holds and how they connect; read this file and the documents it names for your work before changing the harness.

## Documents

Each document answers one question. Work starts from the plan, is checked against the architecture, and leaves every document it touched in step with the code.

| Document | Answers | Read it | Update it |
|---|---|---|---|
| [Project navigation](project/README.md) | Where the project is now, how it got there, what is planned, what the latest test data shows | Before any evaluation, RRSI or direction work | [`state.md`](project/state.md) after every decision; the rest as its own instructions say |
| [Evaluation guide index](eval-train/guide/README.md) | Every study guide and operator procedure, by question | Before an evaluation study | When a guide document is added or retired |
| [`docs/EVALUATION_METHODOLOGY.md`](docs/EVALUATION_METHODOLOGY.md), [`docs/EVALUATION_AND_TRAINING.md`](docs/EVALUATION_AND_TRAINING.md), [`docs/EVALUATION_IMPLEMENTATION_PLAN.md`](docs/EVALUATION_IMPLEMENTATION_PLAN.md), [`docs/TOKEN_EFFICIENCY_BENCHMARK_RUNBOOK.md`](docs/TOKEN_EFFICIENCY_BENCHMARK_RUNBOOK.md) | How a result is measured and read, what the evaluation suite holds, how a benchmark is run | Before any measurement (*Decision values are measured, not chosen*; *Framework first*, step 6) | When the suite or the protocol changes |
| [`docs/archive/IMPLEMENTATION_PLAN_COMPLETED.md`](docs/archive/IMPLEMENTATION_PLAN_COMPLETED.md) (the plan) | What the harness is meant to be: the four layers, which layer decides and which enforces, what each mechanism replaces, the phases | Before designing, inventorying or judging any part: read what it says about that part | Only when the owner changes the design, with the date and the reason |
| [`docs/INTEGRATION_AND_EVAL_ROADMAP.md`](docs/INTEGRATION_AND_EVAL_ROADMAP.md) | Which connections between the parts are missing, the open decisions, the next steps in order | Before integration work | When a connection is made or a decision settles |
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | What is built today, layer by layer, and each layer's boundary rule | Before changing a crate | In the same change as the code |
| [`README.md`](README.md) | The same for a reader outside: how the agent is put together, its checks, providers, commands and tests | Once | In the same change as the code |
| [Desktop migration plan](docs/REMOTE_DESKTOP_PLAN.md) | Where the working copy, model and evaluator belong and what permits cutover | Before migrating a checkout or changing the launcher | When a phase passes or a host boundary changes |
| [Remote operator guide](docs/REMOTE_DESKTOP_RUNBOOK.md) | How to connect, work, recover sessions and run isolated evaluations | Before operating the desktop from a laptop | When commands, paths or recovery procedures change |
| [`ongoing-issues/README.md`](ongoing-issues/README.md) and its files | Where the code falls short of the plan or of its own documents, one file per problem | Before starting | When a problem is found or fixed (*Logging an issue*) |
| [`docs/FUTURE_AVENUES.md`](docs/FUTURE_AVENUES.md) | Ideas that are neither built nor planned | Before proposing a direction | When an idea is discussed, adopted or dropped |
| [`docs/BRIDGE_IMPLEMENTATION_BRIEF.md`](docs/BRIDGE_IMPLEMENTATION_BRIEF.md), [`docs/BRIDGE_NEON_PROMPT.md`](docs/BRIDGE_NEON_PROMPT.md) | The desktop-app bridge driver and the prompt that starts its chat | Before changing the bridge | With the bridge |
| `docs/spikes/` | Small crates that prove one thing by a run | When an issue file cites one | When the thing it proves is built into the workspace: delete it |
| `docs/visual-aids/` | The architecture as a PDF | When a picture helps | Rebuild with `build-pdf.sh` when the plan or the architecture changes |
| Rig's `PLUGINS.md` (`~/.cargo/registry/src/*/rig-harness-<version>/`) | What Rig's kernel and plugins provide | Before any harness mechanic (*Framework first*) | Not ours; the table in *Framework first* is corrected when the Rig version changes |

How they connect:

- **The plan says what is meant, the architecture says what is built, an issue is a difference between the two, and this file says how to work.** A difference between the plan and the code is never left silent. It is fixed, or logged in `ongoing-issues/` with the plan's line quoted, or, when the owner decided against the plan, written into the plan with the date.
- **A claim about what the plan says cites it** (`docs/archive/IMPLEMENTATION_PLAN_COMPLETED.md:<line>`), like any other claim (*Evidence before claims*). The plan was first written outside this repository; the copy in `docs/archive/` is the one to read and cite.
- **Documents point at each other by relative link.** An issue file links the plan line and the architecture row it concerns. An architecture row with an open issue names the issue's file. A new document gets a row in the table above, or a line in the [evaluation guide index](eval-train/guide/README.md) if it is an evaluation study, and a link from the document it belongs with.
- `docs/evaluation` resolves to `eval-train/guide` and `docs/results` to `eval-train/results`. Edit each document at its source. Keep dated evidence separate from current operating instructions.
- Git ignores most of `docs/`. The exceptions in [`.gitignore`](.gitignore) include the evaluation methodology, bridge prompt and both remote desktop documents. Check new links against the files available in a fresh checkout.

## Before starting

- Read what the plan says about the part you will touch, then that part's row in `docs/ARCHITECTURE.md` (*Documents*). An inventory or a design that was not checked against the plan is not finished. On 2026-12-07 an inventory for moving the harness onto Rig's kernel treated the guardrails as gates that always run, where the plan has the policy choose them per turn (`ongoing-issues/guardrails-chosen-by-permission-mode-not-per-turn.md`); the owner's correction: "the guard rails are supposed to be applied dynamically as well, actually look at the plans!"
- Read `ongoing-issues/README.md`. If the work touches an open issue, read that file, and do not log the same problem again.
- Run `git status`. Another agent may have uncommitted work here; do not change a public signature it depends on without checking first.
- Evaluation output is not in the working copy. `eval-train/artifacts/` and `eval-train/trials/` are emptied into Dropbox by `scripts/sync-dropbox-storage.sh`, so an empty folder does not mean a result was never produced. Where the archives are and how to get one back is in `README.md`, *Evaluation output is kept in Dropbox, not in the repository*. Do not run a benchmark that reads an earlier result without restoring it first.
- Read *Framework first* below, and Rig's plugin guide (`~/.cargo/registry/src/*/rig-harness-<version>/PLUGINS.md`), before designing anything that touches a turn, a tool, the prompt, a session or the terminal view.

## Engineering judgment

Work from the C++ problem the user needs solved. Inspect a representative request, the affected code and an attempt when available. Explain where the difficulty lies and what the harness can change. Choose evidence that could overturn that explanation. The measurement rules below govern claims about behavior. They leave the engineering judgment about which problem to solve to you.

When the owner corrects an assumption, update the existing decision where the next session will encounter it. For evaluation work, read [the workload decisions](eval-train/guide/decisions.md) and the active PC's `eval-train/evaluation_decisions.json`. Keep the rationale with the decision and identify what would justify reopening it.

## Evidence before claims

A claim about the harness (what a function does, who calls it, whether a check runs, why a run failed) is made only after the evidence for it is gathered, never the other way round.

1. **Collect first.** Gather the facts before forming a view: read the code from its real entry point (the CLI in `crates/codebox-cli/src/main.rs`, then `HarnessRunner` or `InteractiveSession`, then the agent loop), run the command, or read the trace. For a question about every site (every caller, every unused item, every document statement), use a search that lists them all, or hand the collection to an inquiry worker with stated criteria, then check its items yourself.
2. **Cite and quote.** Every claim names `path:line` and quotes the text it rests on. A claim about reach names the command that measured it and what it returned.
3. **Reproduce behaviour.** A claim about what the agent does at run time rests on a run: `codebox-rig ... --trace-out <file>` for a turn, the stage traces in `.codebox/workflows/<run_id>-traces/` for a workflow, or a small scratch crate that calls the function on the smallest input whose right answer you know. A model's own description of what happened is not evidence; its trace is.
4. **Try a control.** When a run shows a failure, run a case that should pass the same way (for the classifier, a plain edit request beside the failing one), so the finding is about the mechanism and not about one input.
5. **State confidence.** *Verified*: read and run. *Traced*: followed end to end but not run. *Suspected*: worth checking, with what would settle it. Keep inference apart from fact.
6. **Never print secrets.** Credentials (API keys, the Jev token in `~/.treejev/config.json`) are checked by length or prefix only.

## Instructions to a model are literal

A model does what an instruction's words say, not what its writer meant by them. Every text the harness sends a model is therefore written as the exact action wanted and checked by reading it literally. That covers a tree's directive (`crates/codebox-rig-adapter/trees/*.json` and a project's trees), a check's feedback (`checks.rs`, the `kernel_*` plugins), a system prompt or prompt section (`prompt.rs`, `kernel_run.rs`, `kernel_session.rs`), a tool's description, and the layout of a rendered prompt (`cli_driver.rs`).

The owner's words (2026-12-08): "If the harness says 'send the full reply', it is going to do what that logically means, not interpret it. Instructions need to be specific, they are not vague, general interpretations." The failure behind them: on 2026-12-07 (session `codebox-rig-repl-1796698288`) the model answered an earlier question in place of the user's new message. The response check held the reply with "Send the whole reply again", the model sent the same answer again, twice, and the user saw a repeat of the previous answer.

1. **Name the action as the output wanted.** "Write a new reply to that message", never a phrase whose literal reading is a different action. "Send the reply again" literally means resend the same reply.
2. **Name the object.** Quote what the instruction is about: the user's message (`{{request}}` in a tree's directive), the file, the line, the turn's number. "The request" alone is not enough where the model may have taken another message for it.
3. **State the facts the instruction rests on.** If the model needs a fact to do the right thing, the instruction says it ("The user sees only your new reply").
4. **Read it literally before it ships.** Write down what a model that does exactly what the words say would produce. If that differs from what is wanted, rewrite the instruction. Do the same for any instruction found in passing, and log one that is not fixed in the same change.
5. **A rendered prompt names the message to answer.** A transport that sends the conversation as one text (a command line's `-p`) ends it with the user's latest message and its turn number, and labels tool output as tool output, never as the user's (`render_turn_prompt_with_system` in `cli_driver.rs`).
6. **A changed directive in a bundled tree is measured like any tree change** (*Verifying a change*), and the live failure that prompted it is added to the tree's probe set.

## One contract for every model transport

A model transport (Rig's provider for an API, a command line, the bridge) is a module behind one contract. It is never a separate path that sends the model something different without the user being told. The owner's words (2026-12-08): "This was supposed to be a modular, deterministic mechanism that can be applied across models, not a cross procedural bridge that does entirely different things without even telling the user." The failure behind them: the Claude command line resumed its session and was sent only the new messages, while the `agy` command line was sent the whole conversation at every model step, on every tool call. On 2026-12-07 that was a 550 KB prompt for one short message. Nothing told the user, because `supports_session_resume` defaulted to `false`.

1. **A backend states every behaviour that changes what the model is sent.** It never inherits a default. A command-line backend states its `continuity` (`Continuity::Resumes` or `Continuity::ResendsHistory`, `CliBackend` in `cli_driver.rs`) and implements `build_invocation_with_resume`. A trait method that decides what the model receives has no default body.
2. **The user can see which behaviour ran.** Each step is counted (`resumed_steps` and `full_history_steps` in `CliSessionState`). Each reply's status line shows the prompt's counts (`sent=<n> full/<m> resumed`), and `/status` shows the session's. A new behaviour that changes what the model is sent gets the same treatment before it ships.
3. **A capability one backend has is checked for every backend.** When a backend gains session resume, real token counts or a structured envelope, check each other backend's CLI for the same thing in its documentation, changelog (`agy changelog`) or help, and confirm with one run. Then build it, or log the backend that lacks it in `ongoing-issues/` with what was checked.
4. **The shared driver does the work; the backend supplies only the CLI's flags and envelope.** Resume, the fallback to a whole-conversation resend when a resume fails, the step counts and the prompt layout live in `SubprocessCliDriver` once, so every backend that declares `Resumes` behaves the same way.
5. **A test covers the contract on each backend that declares `Resumes`:** the first step sends the whole conversation, the next sends only the new messages with the session ID, and the counts match (`agy_cli_backend_runs_multi_turn_loop_and_strips_gemini_api_key`, `claude_backend_uses_single_turn_without_json_schema_and_resumes_with_delta`).

## Evaluation research and RRSI

Start from [project/README.md](project/README.md). Run `python3 -B scripts/evaluation-context.py --check` without a decision ID. Compare the complete ledger, relevant sessions and latest results. Record the new decision with its topic updates and a [result record](eval-train/results/RECORD_SCHEMA.md), rewrite [project/state.md](project/state.md), then run both checks again. Verify installed releases separately.

Before settling a hypothesis or running tests, investigate the actual failure and the strongest competing explanations. Read relevant original research, new work outside the existing bibliography, implementations and contrary results. Apply each method to the current evidence and say what would disprove it. Reusing prior decisions is necessary for continuity. It cannot substitute for this investigation or justify an assumption after scoring. See the [decision record](eval-train/results/2026-12-17-discovery.md) and [pre-hypothesis requirements](eval-train/EVALUATION_PLAYBOOK.md#before-forming-a-hypothesis).

For a production change use the [five release decisions](eval-train/guide/promotion.md). Verify the actual installed executable and the review record. A development gain alone cannot authorize deployment.

For the authorized Luna evaluation, carry the [five phases](eval-train/guide/luna-workflow.md) through without asking the owner to start each phase. Inspect failures, fix the cause and check the correction. Keep evidence from different protocols separate, track actual spend and do not substitute a timing rule for measured throughput. A scientific rejection is a decision to report. Do not weaken qualification, private confirmation or regression checks to trigger search.

Read the [decision log](eval-train/evaluation_decisions.json) before proposing a run. Use the [offline study](eval-train/EVALUATION_PLAYBOOK.md#design-study) to check the sample and test rule against plausible gains and unchanged controls. Record the result and reopening conditions before leaving the experiment. Keep the two retired exercise sets for regression checks.

Start with the [research and sampling procedure](eval-train/EVALUATION_PLAYBOOK.md#decide-whether-another-run-can-change-the-decision), the [December 15 evidence](eval-train/results/2026-12-15-calibration-review.md) and the [decision rules](docs/EVALUATION_METHODOLOGY.md#feasibility-before-inference). State which decision a new observation can change. Trace the primary paper to the cited method, check its assumptions against the current controller and replay existing evidence before specifying a run. Record what would change the recommendation.

Distinguish grader qualification, repeatability of an unchanged build, sensitivity to a real intervention and generalization to unseen work. For recursive search apply [the current entry decision](eval-train/guide/rrsi-entry-plan.md). Reuse audited evaluator evidence within its scope and verify the current root separately. Version 2 requires replayed qualification and current root evidence. The [pilot design failed sensitivity](eval-train/results/2026-12-16-rrsi-v2.md). Preserve that hold. Preserve the old procedure for reproducing its studies. Two repeated tree probes below are a routing check. They do not size a model experiment.

## Decision values are measured, not chosen

A threshold, confidence floor, headroom, weight, node wording or routing rule decides what the agent does, so its value is a claim about behaviour and is settled by measurement like any other claim. It is never chosen by feel, copied from a comment, or handed to the owner as a matter of opinion.

1. **Labelled cases first.** Measure against real cases with a known right answer: the probe sets and labelled datasets in the target project's `tooling/treejev/research/*/` (`probes.tsv`, `labelled.jsonl`, `prompts.jsonl` with what each turn actually wrote), or a new set built the same way. Say where each label comes from (an observed outcome, or a named judge's hand label).
   - The harness's own trees in `crates/codebox-rig-adapter/trees/` keep their cases in `trees/probes/<id>.jsonl`: at least one for every action the tree can end in, cases from both sides of each question (a reply that should pass and one that should go back), and every failure seen in a live run added as a case. A tree is written against these cases, not against the one example in mind: the first response tree was written for work requests only, and on a plain "hello" it sent greetings back for a missing outcome and let a reply about the agent's own shell command through.
2. **Split before tuning.** Hold back a test split (`tree-eval split --seed <n> --test-fraction <f>`), tune on dev only, and score the test split once.
3. **Write the selection rule before seeing results**: what counts as better (accuracy, the cost of a wrong escalation against a wrong write grant) and by how much.
4. **Sweep, don't guess.** Run the decision over the dev set at each candidate value and report each value's result; the chosen value is the one the rule picks.
5. **Know the noise.** Run the same cases twice to see how much a live Jev answer varies before reading a difference as real.
6. **Record the run** (dataset, split, version, result) beside the dataset, as `research/*/versions/` and `out/` do, so the next change is judged against it.
   - For a bundled tree the record is `trees/probes/<id>.runs.tsv`, the rows `codebox-tree eval run` writes with each `run_dir` pointing at the copy of its results in `trees/probes/runs/`. `tests/bundled_trees.rs` fails when a bundled tree fails the runtime's structural check, has an action no case ends in, or has no test-split run of its current version, so a tree changed without being measured again does not pass `cargo test --workspace`.

The owner decides what the agent is for and which outcome costs more; the measurement decides the value that achieves it. An issue file never lists a decision value as an owner decision: it says what measurement settles it, and the agent runs it.

## Framework first

A mechanic of the harness is taken from a framework or tool the project can use before it is written here. The owner's words (2026-12-07): "We should always be looking for ways to integrate frameworks and other tools that we can leverage, rather than building everything from scratch, many of the core mechanics of a harness, likely exist inside of rig as extendible apis." Code written here is for what is codebox's own: the decisions (trees, flow, ledger, classifier), the guardrails, the C++ backend and the model transports no framework has.

Before writing or extending a component:

1. **Name the mechanic** in plain words: what it does for the agent (dispatch a tool call, keep the conversation inside the window, save a session).
2. **Look for it**, in this order: the Rig crates (table below), the workspace's other dependencies, then maintained crates. Read the source at the locked version in `~/.cargo/registry/src/*/<crate>-<version>/`. A crate's name, a README line or a memory of an API is not evidence: cite `file:line` for what you found, and for a claim that nothing exists, the search that returned nothing.
3. **If it exists, use it through its extension point:** a plugin added or left out, a system in a stage, a registered tool, a provider, a setting. Do not copy its code, and do not wrap it in a parallel abstraction of our own.
4. **If it exists but lacks something,** write down what it lacks, with the citation, and add only the missing part the way the framework says to add or replace one. A whole mechanic is not rewritten for one missing feature.
5. **If it does not exist,** write it shaped for the framework: on Rig's kernel that is a Bevy plugin whose systems sit in the stage that fits.
6. **Measure a swap.** Replacing a hand-written part with a framework's changes what the model sees (tool names and descriptions, the system prompt, when compaction runs). Those are decision values: run both on the evaluation suite's task set and compare before deleting the old part.
7. **Report the look.** A change that adds a component says what was searched and what was found. A hand-written part that stands in for a framework part without that record is logged in `ongoing-issues/`.

Rig has two runtimes. The coding-agent stack is `rig-ecs` (the kernel), `rig-harness` (sessions, settings, commands, fronts) and the plugin crates `rig-basics` and `rig-tui`; it is the one the workspace declares and fences. `rig-agent` is the classic runner with `AgentHook` and `TurnPolicy`; the workspace does not depend on it. The plan lists it among the wrapped crates and gives its `TurnPolicy` the job of enforcing a turn's tool set (`docs/archive/IMPLEMENTATION_PLAN_COMPLETED.md:24-25`); the kernel's place for that job is an edit of the request's tools in `PrepareSystems::Edit`. The guide to the plugin API is `rig-harness-<version>/PLUGINS.md`.

Where each mechanic is in Rig 0.47.2:

| Mechanic | Rig's part | Extension point |
|---|---|---|
| The turn loop: model calls, tool calls and messages as effects moving through stages | `rig_ecs::AgentPlugin` | A system in `AgentPass`, in `Stage::Prepare`, `Gate` or `Review` (`rig-ecs/src/stage.rs`) |
| Refuse or answer a call before it starts | the kernel | `Decision::decide` in `Stage::Gate`; the first decision wins |
| Wait on async work before deciding | the kernel | A hold (`HoldOf`) carrying a `Running` task, which ends as `Done`; `rig_harness::services::TokioRuntime` for code that needs tokio |
| Change a tool's result or a turn's ending | the kernel | Edit `Outcome` or `TurnOutcome` in `ReviewSystems::Edit` |
| Change a request: prompt, messages, tools, model | the kernel | The `PrepareSystems` phases on `ModelRequest`; `PromptSection` |
| File, search and shell tools | `rig-tools`, `rig_basics::coding_tools` | `add_tool`, `add_open_tool`, `add_tool_per_call` |
| Approval of a call; preview of what it would write | `rig_basics::approval`, `rig_basics::preview` | `NeedsApproval::add`, `Preview` |
| Compaction | `rig_basics::compaction`, `rig-memory` | Its settings, or a replacement plugin |
| Sessions: save, resume, name | `rig-memory`, `rig_basics::sessions` | An implementation of `Store` |
| Subagents | `rig_basics::subagents`, `rig_basics::helpers` | `SpawnSubagent`, `Spawner` |
| Models and providers | `rig_ecs::model::Models` | `Connector::provide`, `Connector::add_sign_in` |
| Project instructions and skills | `rig_basics::agents_md`, `rig_basics::skills` | `PromptSection` |
| Budget, usage, effect log, redaction | `rig_basics::budget`, `rig_basics::telemetry`, `rig_basics::redact` | Each a plugin, on or off |
| Headless and JSON output | `rig_basics::print` | `add_front` |
| Terminal view | `rig-tui` | Panels, transcript looks, status items, key bindings |
| Reload of a running agent | `rig_basics::reload` | `ReloadStatus::ask` |
| Recording and replay | `rig-cassette` | `GateSystems::FromRecord` |
| MCP clients | `rig-rmcp` | `McpConnection` |
| Jev | `rig-typesafeai` | `JevConfig`, `Noul`, `Choice` |
| Slash commands, settings, saved state | `rig-harness` | `add_command`, `add_setting`, `#[reflect(Component, Saved)]` |
| Testing a plugin | A kernel app on `MemoryStore` with a scripted model (`rig-core`, feature `test-utils`) | `MockCompletionModel::from_stream_turns` |

- **The plan says which layer decides a mechanic, and that comes before the table.** The policy chooses a turn's guardrails, tool set and backend (`docs/archive/IMPLEMENTATION_PLAN_COMPLETED.md:35`, "guardrails and lazy `clangd` still toggle per turn"), in place of a "Static always-on" hook layer (`docs/archive/IMPLEMENTATION_PLAN_COMPLETED.md:59`). On the kernel each of them is therefore a system that acts on what the turn's profile switched on, never a gate that always runs (`ongoing-issues/guardrails-chosen-by-permission-mode-not-per-turn.md`).
- The table was read at 0.47.2 and is a starting point, not a substitute for step 2. When the Rig version changes, re-read `PLUGINS.md` and `CHANGELOG.md` of `rig-harness` and correct the table in the same change.
- Every prompt runs on Rig's kernel: the terminal app's daemon, the plain REPL, a headless `-p` run and the workflow's model stages, and the kernel is part of every build (there is no feature for it). The first part built on the kernel is the project's flow (`crates/codebox-rig-adapter/src/kernel_flow.rs`), and it is the worked example of a plugin with async decisions: a hold on the effect, the question on the kernel's tokio runtime, the answer applied in the stage. `ongoing-issues/loop-hand-written-where-rig-provides.md` holds the inventory and the order of work.
- A check on what a tool call would write reads Rig's preview of the call, and a check on what it did write reads the facts the tool published. `crates/codebox-rig-adapter/src/kernel_guardrails.rs` is the worked example: it puts `rig_basics::preview::Preview` on a call whose `Footprint` names the files it writes, reads each `FileChange`'s `before_text` and `after_text()`, and reads `FilesChanged` from a settled call's `Published`. A check written this way holds for every tool, so the result of a tool is never recomputed by hand for one tool's arguments. What the kernel plugins share (a question asked off the main thread behind a hold, a turn sent back with feedback) is in `kernel_hold.rs`; a new plugin uses it.
- A tool of the harness's own is registered the way its needs say. One that needs only the directory its call works in is built per call (`add_tool_per_call`, `PerCallTool::at`). One that needs the app's data, such as the lines a turn changed, is an open tool that a system answers (`add_open_tool`, `ToolCalled`). `crates/codebox-rig-adapter/src/kernel_tools.rs` has one of each. What the tool does stays one function that the hand-written loop and the kernel tool both call, until the loop is removed.
- A model is reached through Rig's connector by a `vendor/model` choice. A vendor Rig serves (its catalog lists them, such as `openai`, `anthropic`, `gcp.gemini`, `llamacpp`) is given the harness's key and address with `ConnectOptions`. A transport Rig does not have is a vendor declared with `ProviderId::declare` and served through `Connector::provide`. `crates/codebox-rig-adapter/src/kernel_models.rs` does both. Read the vendor's name from Rig's catalog (`rig-core/src/catalog/models.json`): Gemini's is `gcp.gemini`.
- The harness on the kernel is composed in one place, `add_harness` in `crates/codebox-rig-adapter/src/kernel_run.rs`: a front and the kernel tests both call it, so a new plugin or tool is added there once. A run nobody sits at uses Rig's own loop for one (`rig_basics::print::AppHeadlessExt::run_headless` on `rig_harness::HeadlessPlugins`), not a frame loop of the harness's own.
- A prompt of a session that goes on (the daemon, the REPL) is one kernel run per prompt (`run_session_turn` in `kernel_run.rs`): the agent starts from the session's conversation and the session keeps the one the run ends with; dropping the turn, as Esc does, raises its stop flag and the run ends where it is. A headless prompt and a workflow stage are the same run with no conversation before it. The owner's decision (2026-12-07): the kernel is the only loop. The hand-written loop is deleted (`agent_loop.rs`, its tool executor, its subagent runs, `FlowTurn`), with the public repository's `main` at `366e20d` as its record; what the kernel's plugins still call from it lives in `model_driver.rs` (the turn drivers' trait), `checks.rs` (the stop, reply, post-edit and orphaned-caller checks and the three harness tools' results) and `prompt.rs`. A change to what a run does is made and checked on the kernel only.
- The trace names a tool in the words the evaluation runs were measured on (`read_file`, `run_shell`), not the kernel's (`read`, `shell`), because the evaluation suite reads those names (`eval-train/eval_suite/tool_surface.py`). A kernel tool with a new job gets its trace name in `traced_name`.
- What a turn's policy says about the session goes through `SessionPlugin` (`crates/codebox-rig-adapter/src/kernel_session.rs`): the tools a turn offers are the policy's (`policy_tools`), cut from each request in Rig's `PrepareSystems::Edit`, so a tool left out is not offered and a call of it still reaches the guardrails; the directory is the agent's `WorkDir`; what the model is told of both is a `PromptSection`. A new tool is added to `policy_tools` or the model never sees it.
- The calls of one reply run side by side on the kernel unless one declares that it changes something (`ToolOptions { footprint }`), and each is placed when it is admitted. A tool whose effect later calls of the same reply depend on declares a write and rebuilds the calls that have not started, as `change_directory` does.
- A comparison of two builds of the harness is run with `eval-train/run_eval.py token-matrix --arms codebox-rig --binary <binary>` once for each, each from a copy of its binary, with nothing else using the model. A trial with a provider error is not a result: drop it from `<out>.trials.json` and run again with `--resume`. On 2026-12-07 the local Ollama server was ended several times during such runs and the cause was not found.
- An app that takes many prompts decides each prompt's policy as the prompt arrives (`PolicyPlugin`, `crates/codebox-rig-adapter/src/kernel_policy.rs`); a run of one prompt is given its policy when it is built. Rig's terminal view is such an app (`run_view` in `kernel_view.rs`, `codebox-rig --rig-view`), and a test of it uses Rig's test screen: `rig_tui::add_view`, a `TuiTestScreen`, key events pushed into `PendingInput`, and the screen read with `rows()` (`tests/kernel_view.rs`).
- What a repository writes for agents is a `PromptSection` per agent, rewritten when the agent moves (`DirectivesPlugin`, `kernel_directives.rs`). Nothing the harness tells the model goes into the user's turn.
- A plugin's own tool that every turn must be offered whatever its policy is added to `AlwaysOffered` (`kernel_session.rs`), as the flow's `run_tree` is. What a plugin has to say to the person, not the model, is the kernel's `Notice`; a run nobody sits at reads it from a component on the agent (`FlowReports`).
- Every child process the kernel starts comes from Rig's `Processes` launcher, and the harness removes the keys it holds from it (`HELD_KEYS` in `kernel_run.rs`). A key the harness starts reading is added to that list, and a child started any other way removes them itself.
- A test never lets the harness's response check or classifier reach a live decision model: its project names `{"evaluationMode": "mock"}` in `.treejev.json`, or its run is built with `response: None`. One that did failed 4 of 48 runs on a machine with an account configured.
- A test that needs a model driven through a `ModelTurnDriver` (a command line, the bridge) hosts it on the kernel with `run_with_driver` (`kernel_run.rs`, test only), on tokio's multi-thread flavour, and its stand-in model calls the kernel's tools by the kernel's names.
- More than one session may be working in this repository at once. Before staging, read `git status` for changes that are not this session's and commit only this session's own.
- A test's scratch folder is named by the process and a counter, never by the clock: two tests of `crates/codebox-guardrails/src/shell_writes.rs` shared a clock-named folder and one deleted it under the other, 37 failures in 400 runs before the change and 0 after.
- A control that leaves its test passing is a finding about the test. Rewrite the test until the control fails it, and say so in the issue file.
- Before adding a mechanic to the harness, the terminal view or the daemon, check the table. When the kernel has it, the addition is built as a plugin, or the reason it cannot be yet is written in that issue file.

## The project's decisions run inside the harness

codebox-rs is its own system: a harness, a policy runtime and Rig, fitted together. Its tree runtime, flow runtime and ledger are its own parts and are named as such, in code, documents, reports and commit messages. TreeJev is named only for where a file format, a behaviour or a measurement came from, and in real paths and variable names (`tooling/treejev/trees`, `~/.treejev/config.json`). The owner's words (2026-12-07): "we are not working on treejev anymore, that is not the relevant system. we are working on the codebox-rs system."

codebox-rs took over the job TreeJev and the CodeBox hooks did for a project (the plan, [`docs/archive/IMPLEMENTATION_PLAN_COMPLETED.md`](docs/archive/IMPLEMENTATION_PLAN_COMPLETED.md), section 3): every decision TreeJev makes for a project has to be made here, on a live path, from the same source.

- **Same trees, same flow.** The decisions live in the project's tree and flow files (`tooling/treejev/trees/*.json`, `tooling/treejev/flows/*.json`). A port that hard-codes a tree's questions in Rust, or collapses a tree into fewer questions, is not parity: it drops the nodes, thresholds and wordings the probes tuned, and it cannot be re-tuned without a code change.
- **Same measurements.** A ported decision is run over the probes and datasets its tree was tuned on, and matches TreeJev's result on them before it replaces TreeJev.
- **Replace the system inside the harness; do not plug an agent into tools.** codebox-rs is a controlled harness that owns the agent loop, so TreeJev's runtime (trees, flow lanes, owed checks, the turn record, the ledger) is a library the loop calls in-process at its own prompt, pre-tool, post-tool and stop points, acting on the lane's outcome (context, blocks, reports, stop) directly. TreeJev's interfaces exist because Claude Code is an agent outside TreeJev that can reach it only through them: the MCP server and its `treejev_*` tools, the `treejev hook` JSON for Claude and Antigravity, the plugin hook wiring. They are not ported as interfaces. A tree the flow hands to the agent becomes one of the loop's own tools, dispatched to `trees::run_tree`. A command-line adapter that mirrors a TreeJev interface (`codebox-tree hook`) exists only to compare the port with TreeJev in tests, and is never the integration path. Before porting a TreeJev module, ask whether it is a decision or measurement the harness must make, or an adapter for an outside agent. The migration plan already says so: `TreeJev/.claude/context/RustMigration/rust-integration-analysis.md:57` replaces "`TreeJev` Node.js/TS runtime + MCP bridge" with "Native `rig-typesafeai` + `graph-flow` in a single Rust binary".
- **Build on what Rig provides; take the originals' purpose, not their shape.** The goal is a harness, a runtime and an agent framework that fit together, not a second copy of TreeJev and CodeBox in Rust and not a hand-written substitute for the framework.
  - *Framework first* above is the procedure for the framework half. The trees' Jev calls go through `rig-typesafeai` for this reason; the hand-written HTTP client that copied TreeJev's wire was removed.
  - Before porting a TreeJev or CodeBox mechanism, say what it is for, then ask whether a harness that owns the loop reaches that purpose more directly. Port the decision, not the workaround. Examples already settled: a flow failure is an error the loop stops on, not a "repair mode" that asks the agent to fix its own gates; a tree handed to the agent and not run is a retry with feedback, not a halted session; a tree's inputs are declared in the flow and read from what the harness holds, not gathered by a shell command reading another agent's transcript; turn records sit with the harness's session data, not in `~/.treejev`.
  - What carries over unchanged is what was tuned or measured: the tree files, their thresholds and wordings, the flow document that says which tree decides at which point, and the labelled data. A departure from the originals in those needs a measurement, as *Decision values are measured, not chosen* says.
  - A decision shaped for the loop uses the framework's vocabulary. The flow's decisions (`TurnStart`, `ToolGate`, `ToolNote`, `TurnEnd` in `codebox-runtime/src/flow/harness.rs`) run at the kernel's stages in `crates/codebox-rig-adapter/src/kernel_flow.rs`: a turn start holds the user's message at `Gate` and adds the directive to it, a tool gate is a `Gate` decision, a tool note is a `Review` edit of the result, and a turn end holds the turn's proposed `TurnOutcome` and sends feedback as the turn's next step. All four are verified by `tests/kernel_flow.rs`, each with a control.
- **Inventory, not impression.** Whether parity holds is answered from a row per flow step, per owed check and per tree (what it does, the codebox-rs code that does it, the live path that reaches it), gathered by search, never by recalling what was built.

## Logging an issue

Any problem found in passing that is not fixed in the same change goes into `ongoing-issues/`.

- One Markdown file per issue, named for the problem in plain words (`orphaned-caller-matches-bare-names.md`), with: title, **Status**, **Priority** (P0-P3, defined in `ongoing-issues/README.md`), **Confidence**, **Found** (date and commit), *What happens*, *Evidence* (citations, quotes, commands and runs), and *What would settle it*. Decisions that belong to the owner go in their own section.
- When the problem is a departure from the plan, quote the plan's line, link the issues it overlaps, and name the issue's file in the row of `docs/ARCHITECTURE.md` it concerns.
- Add a row to the table in `ongoing-issues/README.md`.
- Before relying on an entry, re-check its citations against the working tree: line numbers drift.
- When an issue is fixed, confirm the fix with the check its file names, then delete the file and its row. Fixed issues are not kept.

## Maintaining documentation

Documentation is part of every change, not a later task.

- **What is documentation here:** every document in the table under *Documents* and in the evaluation guide index, and the CLI `--help` text in `crates/codebox-cli/src/main.rs`.
- **Keep the links whole.** A document that is added, renamed or removed is added to, renamed in or removed from that table and every document that links it, in the same change.
- **When a change alters behaviour a document describes** (a check, a tool given to the model, a CLI flag or subcommand, an environment variable, a stage, a default, a test command), update every document that describes it in the same change.
- **Check, don't assume.** After the update, check each statement you touched against the code or a run. Test counts and commands are measured by running them, not copied.
- **Periodically,** list every statement in the documents that names a part of the harness (an inquiry over `README.md` and `docs/`), check each against the code, and fix or log what no longer holds.
- A statement found wrong but not fixed in the same change is logged in `ongoing-issues/` like any other issue.

## Verifying a change

Run all of these before reporting work done. Check free space before linking the Rust tests. On December 16 a default build exhausted 4.7 GiB of free PC storage. For a space-constrained build use a separate Cargo target directory on a volume with adequate space and set `CARGO_PROFILE_TEST_DEBUG=0`, `CARGO_PROFILE_DEV_DEBUG=0` and `CARGO_INCREMENTAL=0`. Scope those Cargo settings to the Rust commands. If the disposable target is outside the checkout, link the repository scripts into the new target with `ln -s "$PWD/scripts" "$CARGO_TARGET_DIR/scripts"` from the repository root. The bridge discovery test searches the executable’s ancestors for `scripts/bridge-nudge.sh`. Unset `CARGO_TARGET_DIR` before pytest so the imported Rust exercise builds the starter and solution in separate directories. On the development PC, load Cargo with `source "$HOME/.cargo/env"` in non-login shells before running the imported Rust exercise. Activate the evaluator test environment with `source "$HOME/.local/share/codebox-venv/bin/activate"` and set `export POLYGLOT_DIR="$HOME/.local/share/codebox-fixtures/polyglot-7e0611e"` before pytest. Follow the [operator guide](docs/REMOTE_DESKTOP_RUNBOOK.md#daily-use) for other hosts.

```bash
cargo test --workspace
cargo xtask check-boundaries
cargo clippy -p codebox-guardrails -p codebox-runtime -p codebox-cxx -p codebox-rig-adapter --all-targets
cargo clippy -p codebox-cli --all-targets
cargo fmt --all --check
cd eval-train && python3 -m pytest -q tests
```

- Run clippy per package: on 2026-12-07 a single `cargo clippy --workspace` run left out 4 warnings in `codebox-rig-adapter` that the per-package run reported.
- The workspace was formatted with default `rustfmt` and every crate was clippy-clean on 2026-12-18; keep both passing.
- When the change affects what the agent does at run time (a check, a tool, the classifier, a driver), confirm it in a live run with a trace, and in a scratch project rather than in a real repository when the run writes files.
- A change to a bundled tree is measured before it ships. Copy the tree into a scratch root as `treejev/trees/<id>.json`, run `codebox-tree eval run --dataset crates/codebox-rig-adapter/trees/probes/<id>.jsonl --tree <id> --root <scratch root> --split dev --out <dir>` twice to see the noise, tune on dev only, score the test split once with `--split test --final`, and add the rows and results to the record. Then confirm it in a live run of the harness on the prompt that showed the failure and on a control that should pass.

## Reporting

Report what was done, the measured result, and what is left: the open issues the work found, with their files in `ongoing-issues/`. A change that added a component also says where it looked for an existing one (*Framework first*, step 7).
