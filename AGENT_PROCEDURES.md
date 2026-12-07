# Agent procedures

How an agent works in this repository. Read it, `README.md` and `ongoing-issues/README.md` before changing the harness.

## Before starting

- Read `ongoing-issues/README.md`. If the work touches an open issue, read that file, and do not log the same problem again.
- Run `git status`. Another agent may have uncommitted work here; do not change a public signature it depends on without checking first.
- Read *Framework first* below, and Rig's plugin guide (`~/.cargo/registry/src/*/rig-harness-<version>/PLUGINS.md`), before designing anything that touches a turn, a tool, the prompt, a session or the terminal view.

## Evidence before claims

A claim about the harness (what a function does, who calls it, whether a check runs, why a run failed) is made only after the evidence for it is gathered, never the other way round.

1. **Collect first.** Gather the facts before forming a view: read the code from its real entry point (the CLI in `crates/codebox-cli/src/main.rs`, then `HarnessRunner` or `InteractiveSession`, then the agent loop), run the command, or read the trace. For a question about every site (every caller, every unused item, every document statement), use a search that lists them all, or hand the collection to an inquiry worker with stated criteria, then check its items yourself.
2. **Cite and quote.** Every claim names `path:line` and quotes the text it rests on. A claim about reach names the command that measured it and what it returned.
3. **Reproduce behaviour.** A claim about what the agent does at run time rests on a run: `codebox-rig ... --trace-out <file>` for a turn, the stage traces in `.codebox/workflows/<run_id>-traces/` for a workflow, or a small scratch crate that calls the function on the smallest input whose right answer you know. A model's own description of what happened is not evidence; its trace is.
4. **Try a control.** When a run shows a failure, run a case that should pass the same way (for the classifier, a plain edit request beside the failing one), so the finding is about the mechanism and not about one input.
5. **State confidence.** *Verified*: read and run. *Traced*: followed end to end but not run. *Suspected*: worth checking, with what would settle it. Keep inference apart from fact.
6. **Never print secrets.** Credentials (API keys, the Jev token in `~/.treejev/config.json`) are checked by length or prefix only.

## Decision values are measured, not chosen

A threshold, confidence floor, headroom, weight, node wording or routing rule decides what the agent does, so its value is a claim about behaviour and is settled by measurement like any other claim. It is never chosen by feel, copied from a comment, or handed to the owner as a matter of opinion.

1. **Labelled cases first.** Measure against real cases with a known right answer: the probe sets and labelled datasets in the target project's `tooling/treejev/research/*/` (`probes.tsv`, `labelled.jsonl`, `prompts.jsonl` with what each turn actually wrote), or a new set built the same way. Say where each label comes from (an observed outcome, or a named judge's hand label).
2. **Split before tuning.** Hold back a test split (`tree-eval split --seed <n> --test-fraction <f>`), tune on dev only, and score the test split once.
3. **Write the selection rule before seeing results**: what counts as better (accuracy, the cost of a wrong escalation against a wrong write grant) and by how much.
4. **Sweep, don't guess.** Run the decision over the dev set at each candidate value and report each value's result; the chosen value is the one the rule picks.
5. **Know the noise.** Run the same cases twice to see how much a live Jev answer varies before reading a difference as real.
6. **Record the run** (dataset, split, version, result) beside the dataset, as `research/*/versions/` and `out/` do, so the next change is judged against it.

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

Rig has two runtimes. The coding-agent stack is `rig-ecs` (the kernel), `rig-harness` (sessions, settings, commands, fronts) and the plugin crates `rig-basics` and `rig-tui`; it is the one the workspace declares and fences. `rig-agent` is the classic runner with `AgentHook`; the workspace does not depend on it. The guide to the plugin API is `rig-harness-<version>/PLUGINS.md`.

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

- The table was read at 0.47.2 and is a starting point, not a substitute for step 2. When the Rig version changes, re-read `PLUGINS.md` and `CHANGELOG.md` of `rig-harness` and correct the table in the same change.
- The harness does not run on the kernel yet. `ongoing-issues/loop-hand-written-where-rig-provides.md` holds the inventory, the verified example (`docs/spikes/rig-flow-gate/`) and the order of work.
- Before adding a mechanic to the hand-written loop, terminal view or daemon, check the table. When the kernel has it, the addition is built as a plugin, or the reason it cannot be yet is written in that issue file.

## Parity with TreeJev

codebox-rs replaces TreeJev and the CodeBox hooks it runs (`TreeJev/.claude/context/RustMigration/`): every decision TreeJev makes for a project has to be made here, on a live path, from the same source.

- **Same trees, same flow.** The decisions live in the project's tree and flow files (`tooling/treejev/trees/*.json`, `tooling/treejev/flows/*.json`). A port that hard-codes a tree's questions in Rust, or collapses a tree into fewer questions, is not parity: it drops the nodes, thresholds and wordings the probes tuned, and it cannot be re-tuned without a code change.
- **Same measurements.** A ported decision is run over the probes and datasets its tree was tuned on, and matches TreeJev's result on them before it replaces TreeJev.
- **Replace the system inside the harness; do not plug an agent into tools.** codebox-rs is a controlled harness that owns the agent loop, so TreeJev's runtime (trees, flow lanes, owed checks, the turn record, the ledger) is a library the loop calls in-process at its own prompt, pre-tool, post-tool and stop points, acting on the lane's outcome (context, blocks, reports, stop) directly. TreeJev's interfaces exist because Claude Code is an agent outside TreeJev that can reach it only through them: the MCP server and its `treejev_*` tools, the `treejev hook` JSON for Claude and Antigravity, the plugin hook wiring. They are not ported as interfaces. A tree the flow hands to the agent becomes one of the loop's own tools, dispatched to `trees::run_tree`. A command-line adapter that mirrors a TreeJev interface (`codebox-tree hook`) exists only to compare the port with TreeJev in tests, and is never the integration path. Before porting a TreeJev module, ask whether it is a decision or measurement the harness must make, or an adapter for an outside agent. The migration plan already says so: `TreeJev/.claude/context/RustMigration/rust-integration-analysis.md:57` replaces "`TreeJev` Node.js/TS runtime + MCP bridge" with "Native `rig-typesafeai` + `graph-flow` in a single Rust binary".
- **Build on what Rig provides; take the originals' purpose, not their shape.** The goal is a harness, a runtime and an agent framework that fit together, not a second copy of TreeJev and CodeBox in Rust and not a hand-written substitute for the framework.
  - *Framework first* above is the procedure for the framework half. The trees' Jev calls go through `rig-typesafeai` for this reason; the hand-written HTTP client that copied TreeJev's wire was removed.
  - Before porting a TreeJev or CodeBox mechanism, say what it is for, then ask whether a harness that owns the loop reaches that purpose more directly. Port the decision, not the workaround. Examples already settled: a flow failure is an error the loop stops on, not a "repair mode" that asks the agent to fix its own gates; a tree handed to the agent and not run is a retry with feedback, not a halted session; a tree's inputs are declared in the flow and read from what the harness holds, not gathered by a shell command reading another agent's transcript; turn records sit with the harness's session data, not in `~/.treejev`.
  - What carries over unchanged is what was tuned or measured: the tree files, their thresholds and wordings, the flow document that says which tree decides at which point, and the labelled data. A departure from the originals in those needs a measurement, as *Decision values are measured, not chosen* says.
  - A decision shaped for the loop uses the framework's vocabulary. The flow's decisions (`TurnStart`, `ToolGate`, `ToolNote`, `TurnEnd` in `codebox-runtime/src/flow/harness.rs`) map onto the kernel's stages: a turn start is a `Prepare` edit, a tool gate is a `Gate` decision, a tool note is a `Review` edit of the result, and a turn end is a held or carried-on `TurnOutcome`. The tool gate is verified as a plugin in `docs/spikes/rig-flow-gate/`; the other three are traced, not run.
- **Inventory, not impression.** Whether parity holds is answered from a row per flow step, per owed check and per tree (what it does, the codebox-rs code that does it, the live path that reaches it), gathered by search, never by recalling what was built.

## Logging an issue

Any problem found in passing that is not fixed in the same change goes into `ongoing-issues/`.

- One Markdown file per issue, named for the problem in plain words (`orphaned-caller-matches-bare-names.md`), with: title, **Status**, **Priority** (P0-P3, defined in `ongoing-issues/README.md`), **Confidence**, **Found** (date and commit), *What happens*, *Evidence* (citations, quotes, commands and runs), and *What would settle it*. Decisions that belong to the owner go in their own section.
- Add a row to the table in `ongoing-issues/README.md`.
- Before relying on an entry, re-check its citations against the working tree: line numbers drift.
- When an issue is fixed, confirm the fix with the check its file names, then delete the file and its row. Fixed issues are not kept.

## Maintaining documentation

Documentation is part of every change, not a later task.

- **What is documentation here:** `README.md` (tracked; how the agent is put together, its checks, providers, commands and tests), `docs/ARCHITECTURE.md` (local; layer by layer, with its own maintenance rule), `docs/EVALUATION_METHODOLOGY.md` (tracked; how evaluation results are read), CLI `--help` text in `crates/codebox-cli/src/main.rs`, this file and `ongoing-issues/`.
- **When a change alters behaviour a document describes** (a check, a tool given to the model, a CLI flag or subcommand, an environment variable, a stage, a default, a test command), update every document that describes it in the same change.
- **Check, don't assume.** After the update, check each statement you touched against the code or a run. Test counts and commands are measured by running them, not copied.
- **Periodically,** list every statement in the documents that names a part of the harness (an inquiry over `README.md` and `docs/`), check each against the code, and fix or log what no longer holds.
- A statement found wrong but not fixed in the same change is logged in `ongoing-issues/` like any other issue.

## Verifying a change

Run all of these before reporting work done, and report their results exactly:

```bash
cargo test --workspace
cargo xtask check-boundaries
cargo clippy -p codebox-guardrails -p codebox-runtime -p codebox-cxx -p codebox-rig-adapter --all-targets
cargo clippy -p codebox-cli --all-targets
cd eval-train && python3 -m pytest -q tests
```

- Run clippy per package: on 2026-12-07 a single `cargo clippy --workspace` run left out 4 warnings in `codebox-rig-adapter` that the per-package run reported.
- `cargo fmt --check` fails on most files at the time of writing (see `ongoing-issues/build-hygiene-warnings-and-formatting.md`); format the files you change, but do not reformat the rest unasked.
- When the change affects what the agent does at run time (a check, a tool, the classifier, a driver), confirm it in a live run with a trace, and in a scratch project rather than in a real repository when the run writes files.

## Reporting

Report what was done, the measured result, and what is left: the open issues the work found, with their files in `ongoing-issues/`. A change that added a component also says where it looked for an existing one (*Framework first*, step 7).
