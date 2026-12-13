# codebox-rs

`codebox-rig` is an agent harness cli written in Rust for c++ engineering.

Agents working on this repository follow [`AGENT_PROCEDURES.md`](AGENT_PROCEDURES.md), whose *Documents* section says what each document holds and how they connect; known open problems are logged in [`ongoing-issues/`](ongoing-issues/README.md).

## How it is put together

**Framework: [`rig`](https://crates.io/crates/rig).** A third-party Rust library that supplies the building blocks for talking to language models: message and tool-call types, model clients, and streaming. It doesn't decide anything about how the agent behaves. `rig` is still pre-1.0 and its API changes between releases, so only one crate here is allowed to import it. `cargo xtask check-boundaries` fails the build if another crate does, which means a `rig` upgrade touches one crate instead of the whole workspace.

**Harness: `crates/codebox-rig-adapter`.** The harness runs the agent on Rig's kernel, as plugins: the kernel sends the conversation to the model, carries out the tool calls the model asks for, and feeds the results back until the turn is done, and the harness's plugins decide at the kernel's stages. Guardrails are applied there, at the moment a tool call would change something on disk. The harness also holds the provider drivers (subscription CLIs and the desktop bridge; a model behind an API is served by Rig's own provider), counts tokens, and writes the session record.

**Runtime: `crates/codebox-runtime`.** The runtime holds policy: what a given turn is allowed to do, rather than how it is carried out. A turn profile sets the kind of turn (chat, inquiry, analysis, code or deep), whether files may be written, whether work goes to subagents, and which guardrails are active. The harness reads the profile and enforces it. A project's flow can choose the guardrails of each action its turn tree can take (`guardrails` on the flow's turn step); otherwise the list follows the write permission, where the design has the policy choose it turn by turn (`ongoing-issues/guardrails-chosen-by-permission-mode-not-per-turn.md`). The profile comes from a classifier: by default the CLI asks Jev (through `rig-typesafeai`) what kind of turn a request is and whether it asks for changes, and falls back to a keyword heuristic when Jev is unavailable or unsure; an unsure answer never grants writes. `CODEBOX_CLASSIFIER=heuristic` turns Jev off. The runtime also owns the multi-stage workflow (analyze, review, second opinion, propose, implement, verify), which pauses for approval before implementing and saves its progress so it can be resumed. Each model stage runs as a fresh agent turn: the reading stages are read-only, implement runs with every edit check, and verify runs the C++ checks on the lines implement changed.

The runtime has its own decision-tree runtime (`codebox_runtime::trees`). It loads a project's tree files unchanged (`tooling/treejev/trees/*.json`, or `treejev/trees`, `.treejev/trees`, `.jev/trees`), follows `treeRef` references, walks yes/no, choice, action and encapsulator nodes with local `match` fields and `{{var}}` interpolation, asks the live Jev API with the key from `.treejev.json`, `~/.treejev/config.json` or the environment, and runs a tree over a list of units with its `unitSpec` confidence floor. Its results are the same as those of TreeJev, the tool these files were first written for: `tests/tree_parity.rs` replays 194 runs recorded from `treejev run`. The `codebox-tree` binary (`cargo run -p codebox-runtime --bin codebox-tree`) runs a tree the way `treejev run` does (`codebox-tree run <tree> [--root DIR] [--state JSON | --state-file FILE] [--units JSON] [--mock] [--json]`) and measures one on labelled rows the way CodeBox's `tree-eval` does: `eval split` (stratified by label, Python's seeded shuffle), `eval run` (dev rows, or the held-back test rows once with `--final`, writing `results.jsonl`, `score.json`, `report.md`, `runs.tsv` and `test-ledger.tsv`) and `eval compare` (rows fixed and broken between two runs). It reads and writes the same files as `tree-eval`, so a study begun with one continues with the other. The parity fixtures that hold a project's own trees and prompts are not in the repository (`crates/codebox-runtime/tests/fixtures/README.md`). The flow runtime is ported as well (`codebox_runtime::flow`): for a project that names a flow for this harness, the agent loop asks it when a turn starts, before and after each tool call and when the turn ends, and the flow's turn tree decides whether the turn may write in place of the classifier. The checks an action owes run when the flow declares them and has an `owedChecks` step; a check with no form in this harness is listed under the flow's `deferredChecks`. A tree the flow hands the agent, or lists under `agentTrees`, is offered as the `run_tree` tool, whose description says it is the tool the project's instructions call `mcp__treejev__treejev_evaluate`. When a turn ends, the Stop lane's payload carries `reply_read_by`: the trees whose latest run by the agent was given the reply's text (`flow/reply_read.rs`), so a Stop tree can hold a reply no check read. A reply the flow holds stays part of the run's answer, because the flow's directives are written for a reply the person has already read; what the model says after the hold follows it. What is still open is in `ongoing-issues/decision-runtime-connections-open.md`.

The remaining crates sit beside these three:

- `crates/codebox-guardrails` holds the edit checks as plain functions with no model dependencies, so they can be tested alone or reused outside the agent.
- `crates/codebox-cxx` holds the language backends described below.
- `crates/codebox-cli` is the `codebox-rig` binary itself: the terminal UI, the line-based REPL, the headless runner and the subcommands.

## C++ support

A C++ parser ([`tree-sitter-cpp`](https://github.com/tree-sitter/tree-sitter-cpp)) is compiled into the binary, and files are parsed in parallel across cores. Two things use the parse tree:

- The design and readability checks walk the syntax tree instead of matching text. They flag functions over 80 lines, access sections reopened within a class, and the project-specific constructs the rules forbid. Results can be limited to the lines changed in the current turn, so old code doesn't bury new problems.
- Symbol lookup finds the function or class enclosing a given line, so a finding can be reported by name rather than by line number alone.

When the project is C++, the model gets two extra tools. `run_gates` runs those checks. `refactor_tool` runs the clang-based refactoring commands from [CodeBox](https://github.com/EliBaumgardner/CodeBox), which extract, inline, rename and rewrite code and rebuild the project to confirm the result compiles. A second backend can also run CodeBox's own gate scripts in place of the built-in scanner, and the `benchmark` subcommand times the two against each other. A `clangd` client for reference lookups is included in `codebox-cxx` but is not yet wired into the agent loop.

## Repository instructions

The harness puts the repository's instruction files (`CLAUDE.md`, `.claude/CLAUDE.md`, `AGENTS.md`, and the rule files `refactor.toml` names) in the model's system prompt as one section. When the agent moves into another repository with `change_directory`, the section becomes that repository's.

## Edit checks

The harness runs these checks after the model proposes an edit and before the file is written:

- **Permission mode.** In `readonly` mode, edit and shell tools aren't offered to the model at all, and any write that slips through is refused.
- **Moved code.** If an edit adds a new function whose body contains five or more lines that already existed elsewhere in the file, the code is being moved by hand. The model is told to use the extract tool instead.
- **Removed definitions.** If an edit deletes a non-virtual C++ function that is still called elsewhere in the project, the edit is sent back with the count and places of the remaining calls. Calls are found in the syntax tree, so comments and strings don't count; they are matched by the function's last name, so a call to another class's method of the same name also counts.
- **Split ownership.** When work is handed to a delegated agent, the delegate can't touch `Tests/` and the primary agent can't touch the source files it handed over. That keeps the code and the tests that judge it in different hands.

- **Shell writes.** A shell command that writes into the source or test folders by hand (a redirect, `sed -i`, a copy in, a script) is refused; edits go through the edit and refactor tools.

Each check returns one of three answers: allow, retry with a message (often naming the tool to use), or block. A refused edit comes back to the model as a tool result it can act on, so a refusal doesn't end the turn. The turn profile decides which checks are active.

Two more checks run after the fact:

- **After each C++ edit**, the design and readability checks run on the lines this turn changed in that file, and any findings are added to the tool result.
- **Before a reply is accepted**, the C++ checks run on every line the turn changed, and each `file:line` the reply cites must exist on disk. A reply that fails is sent back with the findings, at most twice; findings still failing after that are attached to the reply, and a pass after a hold is noted on it.
- **Before a reply reaches the user**, the response check reads it beside the user's latest message, their earlier messages and the turn's tool calls, when a decision-model account is configured. A reply to a question whether something is feasible goes back unless each case the user named has its own verdict, resting on a tool call that tested it or stated as untested, with every case that is not feasible stated first. A reply to a request for work goes back when it presents a result that does not meet a criterion the user stated (a format, a measure, a case they named) without saying so. Every system prompt ends with the same procedure in words (`CRITERIA_PROCEDURE` in `kernel_run.rs`), so it also reaches a model when no account is configured.

The second-reader tools the hand-written loop had (`consult_analyst`, `run_inquiry`) are not on the kernel yet ([`ongoing-issues/loop-hand-written-where-rig-provides.md`](ongoing-issues/loop-hand-written-where-rig-provides.md), *The loop is removed*).

## Model providers

| Kind | Providers | Notes |
| :--- | :--- | :--- |
| Subscription CLIs | `claude-cli` (default), `agy-cli`, `gemini-cli`, `codex-cli` | Uses a CLI you are already signed in to |
| Direct APIs | `anthropic`, `gemini`, `openai` | Needs an API key; `openai` also works with any compatible server through `CODEBOX_BASE_URL`, such as a local `llama.cpp` |
| Desktop bridge | `bridge` | Hands each turn to a desktop chat app through a local HTTP endpoint; `scripts/codebox-neon` sets this up for the Gemini app on macOS |

How a subscription CLI gets the conversation is the same for every CLI that can resume a session. `claude-cli` and `agy-cli` are sent the whole conversation on the first model step, then only the messages added since, continuing the CLI's own saved session (`--resume` for Claude, `--conversation` for `agy`). The whole conversation is sent again when the system prompt, the model or the history changes, or when the saved session is gone. `gemini-cli` and `codex-cli` are not wired to their CLIs' resume yet and are sent the whole conversation at every step ([`ongoing-issues/gemini-and-codex-cli-resend-whole-history.md`](ongoing-issues/gemini-and-codex-cli-resend-whole-history.md)). Each reply's status line says which happened for that prompt (`sent=<n> full/<m> resumed`), and `/status` gives the session's totals. A whole-conversation prompt ends by naming the user's latest message, so the model answers that message and not an earlier one.

## Sessions and traces

Interactive sessions are recorded as JSONL traces, with secrets scrubbed before anything reaches disk. The trace keeps the full output of each tool call even when the model was only shown a truncated version, so a session can be reviewed exactly as it happened.

While a session runs, its trace stays in `~/.local/share/codebox-rig/active/`. When it ends, the trace is compressed and moved to `codebox-rig/sessions/` in Dropbox, with a small metadata file beside it. Dropbox is found automatically, and without it traces go to a local archive capped at 100 MB. `scripts/sync-dropbox-storage.sh` sweeps up anything left behind and, on macOS, makes the archives online-only so they take no local disk space. The metadata files stay local, so `codebox-rig sessions list` works offline.

A noteworthy turn can be promoted into the failure ledger (`codebox-rig sessions promote`, or `/capsule` inside a session), where it becomes a test case for the evaluation suite.

### Evaluation output is kept in Dropbox, not in the repository

The files the evaluation suite writes are moved out of the working copy to save laptop disk, so `eval-train/artifacts/` and `eval-train/trials/` are normally empty. Look in Dropbox before concluding that a result is missing.

| What | Local folder (emptied) | Where it is now | What it holds |
|---|---|---|---|
| Evaluation artifacts | `eval-train/artifacts/` | `~/Dropbox/codebox-rig/eval-artifacts/artifacts-<date>-<time>.tar.gz` | Token-matrix scorecards and trial files, invalid-run records, proxy logs, benchmark output |
| Training trials | `eval-train/trials/` | `~/Dropbox/codebox-rig/training/trials-<date>-<time>.tar.gz` | Trial exports for training |
| Session traces | `~/.local/share/codebox-rig/active/` | `~/Dropbox/codebox-rig/sessions/` | One compressed trace per finished session |

- **Moving more in.** Run `./scripts/sync-dropbox-storage.sh`. Each run packs what is in the two local folders into a new dated archive, empties them and makes every archive online-only. It needs the Xcode command line tools (`xcrun`) for the online-only step. Archives pile up, one per run, and each holds only what was local when it ran.
- **Getting a file back.** Dropbox keeps the archives online-only, so the first read downloads them and needs a connection. To restore everything from one archive into a scratch folder: `mkdir /tmp/eval-restore && tar -xzf ~/Dropbox/codebox-rig/eval-artifacts/<archive>.tar.gz -C /tmp/eval-restore`. To see what an archive holds without unpacking: `tar -tzf <archive>`.
- **Putting results back where the suite reads them.** Extract into `eval-train/artifacts/` instead, for example to resume a benchmark that reads job folders from `eval-train/artifacts/benchmarks/<split>/` (`eval-train/benchmark_arms.py`) or to rescore a trials file. Extract the archive that has the folder, and run the script again afterwards to move the result out. Scorecards such as `baseline_v1.json` are written there as output.
- **Not moved.** The task files under `eval-train/tasks/` stay in the repository because a run reads them. They are not part of this move. The held-out folders in them are ignored by git and exist only on the machine they were made on.
- **Without Dropbox.** The script stops with an error if it cannot find `~/Library/CloudStorage/Dropbox` or `~/Dropbox`. Set `CODEBOX_DROPBOX_DIR` to the folder to use another place.

## Getting started

For a Mac terminal connected to a Linux development PC, see the [desktop migration plan](docs/REMOTE_DESKTOP_PLAN.md) and [operator guide](docs/REMOTE_DESKTOP_RUNBOOK.md). The guide separates the existing SSH connection from the proposed launcher and describes how to verify a handoff before retiring a local build.

You need a Rust toolchain, plus either a model CLI you're signed in to or an API key.

```bash
cargo build --release
./target/release/codebox-rig                       # interactive session in the current folder
./target/release/codebox-rig --project-dir ~/code/app --mode readonly
./target/release/codebox-rig --provider anthropic --model sonnet
./target/release/codebox-rig -p "Find all callers of processBlock" --json --trace-out trace.jsonl
./target/release/codebox-rig --rig-view            # the same harness under Rig's own terminal view
```

The last form runs one request headless and is what the evaluation suite calls. Every prompt runs on Rig's kernel: the terminal UI's, the REPL's, this headless form's and the workflow's stages. `--kernel` is still accepted from older scripts and changes nothing. `--rig-view` is a second terminal front built from Rig's `rig-tui`: it classifies each prompt as it arrives, shows the turn's mode, backend and directory in its status line, and has `/help` and `/quit`; it has no resume, reload or codebox slash commands yet. The hand-written loop that ran prompts before is deleted from this repository and kept in the public repository's `main` at `366e20d` ([`ongoing-issues/loop-hand-written-where-rig-provides.md`](ongoing-issues/loop-hand-written-where-rig-provides.md)). Inside the terminal UI, `/help` lists the commands, `/mode` switches between read-only and write, and `/restart` rebuilds the binary and reopens the session with its history intact.

Subcommands:

| Command | Purpose |
| :--- | :--- |
| `codebox-rig gates` | Run the design and readability checks on a C++ project |
| `codebox-rig benchmark` | Time the built-in C++ scanner against CodeBox's gate scripts |
| `codebox-rig sessions` | List, show, sync and promote recorded sessions |
| `codebox-rig ledger` | Record and list failure cases |
| `codebox-rig workflow` | Start, resume and inspect multi-stage workflows |

## Evaluation

`eval-train/` is a Python suite that measures the agent on real work. Its tasks come from the history of the C++ project the agent was built for. Some replay a past commit, and others remove a working feature and ask the agent to rebuild it. Each task runs in a Docker container and is graded by that project's own test suite. Scoring separates questions that are easy to blur together: whether the harness mechanics work (speed, token use, citations that point at real lines), whether the task was solved reliably across repeated runs, and whether the resulting code is well structured. `docs/EVALUATION_METHODOLOGY.md` explains how results are read.

### Offline C++ campaigns

Start with the [C++ evaluation playbook](eval-train/EVALUATION_PLAYBOOK.md). The `baseline` command measures one incumbent on development and retention cases. It regrades saved submissions and records repeated successes, failures and provider usage without selecting a candidate. The [four-task example](eval-train/baseline.example.json) needs a real model digest before use.

Run from a separately pinned checkout of the evaluator with Python 3.12 or later. The example uses the existing SequenceTree base image, a Linux build of the CLI at `target/linux/release/codebox-rig-dev` and a local OpenAI-compatible streaming endpoint serving `qwen3:1.7b`. Set the binary paths, provider and revision in your copy of the plan. Relative paths resolve from the plan file.

```bash
cd eval-train
docker build --network none -t codebox-eval-worker:local -f docker/Dockerfile.worker docker
python3 run_eval.py campaign --plan campaign.example.json --out artifacts/control
python3 run_eval.py calibrate --plan calibration.example.json --out artifacts/calibration
```

The first plan runs a same-binary control. The calibration example needs a current Linux build that supports `source_first`. It compares two profiles on that build in explicit code mode and adds an identical baseline copy. The new navigation is opt-in. Use `--turn-profile eval-train/source-first.toml` to test navigation with ordinary turn classification.

The one-repeat example is a diagnostic. Calibration exits with status 2 when evidence is insufficient. Inspect `readiness.json`, `positives.json`, and the per-task results. For a real experiment, predeclare representative independent families, previously solved tasks, a separate validation set, a pinned model revision, at least three repeats and an adequate trial budget. Use a new output directory when inputs change.

Only after successful calibration, run `python3 run_eval.py rrsi-realign --plan plan.json --calibration artifacts/calibration --out artifacts/search --rounds 1` using the calibrated plan. The proposer needs a local `rust:1-bookworm` image and an offline Cargo registry with Linux dependencies. It edits a temporary export of committed source. Neither search nor evaluation changes the deployed harness.

See [campaign design and private confirmation](docs/EVALUATION_METHODOLOGY.md#offline-campaigns) for scoring, session checkpoints, calibration and release review.

## Tests

```bash
cargo xtask check-boundaries
cargo test --workspace
cd eval-train && python3 -m pytest -q tests
```

`tests/test_import_polyglot.py` needs `POLYGLOT_DIR` set to a checkout of the Aider polyglot benchmark; without it, add `--ignore=tests/test_import_polyglot.py`.

`scripts/tui-check.sh` drives the terminal UI inside a detached `tmux` session and prints the screen as text, which makes UI changes checkable from a script.
