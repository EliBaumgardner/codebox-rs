# codebox-rs

`codebox-rig` is a terminal coding agent written in Rust. You give it a repository and a request; it reads and searches the code, edits files, runs commands, and reports back. It grew out of work on a large C++ audio plugin, and most of what sets it apart from a generic agent is aimed at C++. It parses the code it edits, checks each edit before writing it, and records sessions so failures can be studied later.

It builds to a single binary with no Python or Node runtime behind it.

Agents working on this repository follow [`AGENT_PROCEDURES.md`](AGENT_PROCEDURES.md), whose *Documents* section says what each document holds and how they connect; known open problems are logged in [`ongoing-issues/`](ongoing-issues/README.md).

## How it is put together

People use "framework", "harness" and "runtime" loosely when they talk about agents. In this project each word names a separate piece of code with its own job.

**Framework: [`rig`](https://crates.io/crates/rig).** A third-party Rust library that supplies the building blocks for talking to language models: message and tool-call types, model clients, and streaming. It doesn't decide anything about how the agent behaves. `rig` is still pre-1.0 and its API changes between releases, so only one crate here is allowed to import it. `cargo xtask check-boundaries` fails the build if another crate does, which means a `rig` upgrade touches one crate instead of the whole workspace.

**Harness: `crates/codebox-rig-adapter`.** The harness runs the agent loop. It sends the conversation to the model, carries out the tool calls the model asks for, and feeds the results back until the turn is done. Guardrails are applied here, at the moment a tool call would change something on disk. The harness also holds the provider drivers (subscription CLIs, direct APIs and the desktop bridge), counts tokens, and writes the session record.

**Runtime: `crates/codebox-runtime`.** The runtime holds policy: what a given turn is allowed to do, rather than how it is carried out. A turn profile sets the kind of turn (chat, inquiry, analysis, code or deep), whether files may be written, whether work goes to subagents, and which guardrails are active. The harness reads the profile and enforces it. A project's flow can choose the guardrails of each action its turn tree can take (`guardrails` on the flow's turn step); otherwise the list follows the write permission, where the design has the policy choose it turn by turn (`ongoing-issues/guardrails-chosen-by-permission-mode-not-per-turn.md`). The profile comes from a classifier: by default the CLI asks Jev (through `rig-typesafeai`) what kind of turn a request is and whether it asks for changes, and falls back to a keyword heuristic when Jev is unavailable or unsure; an unsure answer never grants writes. `CODEBOX_CLASSIFIER=heuristic` turns Jev off. The runtime also owns the multi-stage workflow (analyze, review, second opinion, propose, implement, verify), which pauses for approval before implementing and saves its progress so it can be resumed. Each model stage runs as a fresh agent turn: the reading stages are read-only, implement runs with every edit check, and verify runs the C++ checks on the lines implement changed.

The runtime has its own decision-tree runtime (`codebox_runtime::trees`). It loads a project's tree files unchanged (`tooling/treejev/trees/*.json`, or `treejev/trees`, `.treejev/trees`, `.jev/trees`), follows `treeRef` references, walks yes/no, choice, action and encapsulator nodes with local `match` fields and `{{var}}` interpolation, asks the live Jev API with the key from `.treejev.json`, `~/.treejev/config.json` or the environment, and runs a tree over a list of units with its `unitSpec` confidence floor. Its results are the same as those of TreeJev, the tool these files were first written for: `tests/tree_parity.rs` replays 194 runs recorded from `treejev run`. The `codebox-tree` binary (`cargo run -p codebox-runtime --bin codebox-tree`) runs a tree the way `treejev run` does (`codebox-tree run <tree> [--root DIR] [--state JSON | --state-file FILE] [--units JSON] [--mock] [--json]`) and measures one on labelled rows the way CodeBox's `tree-eval` does: `eval split` (stratified by label, Python's seeded shuffle), `eval run` (dev rows, or the held-back test rows once with `--final`, writing `results.jsonl`, `score.json`, `report.md`, `runs.tsv` and `test-ledger.tsv`) and `eval compare` (rows fixed and broken between two runs). It reads and writes the same files as `tree-eval`, so a study begun with one continues with the other. The parity fixtures that hold a project's own trees and prompts are not in the repository (`crates/codebox-runtime/tests/fixtures/README.md`). The flow runtime is ported as well (`codebox_runtime::flow`): for a project that names a flow for this harness, the agent loop asks it when a turn starts, before and after each tool call and when the turn ends, and the flow's turn tree decides whether the turn may write in place of the classifier. What is still open is in `ongoing-issues/decision-runtime-connections-open.md`.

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

At the start of a conversation the harness sends the repository's instruction files (`CLAUDE.md`, `.claude/CLAUDE.md`, `AGENTS.md`, and the rule files `refactor.toml` names) to the model as part of the user turn, so the system prompt and tool list stay identical between turns for prompt caching. They are sent again after the history is compacted and when the agent moves into another repository with `change_directory`.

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

When subagents are available the model also gets `consult_analyst`, which gets a second reader's answer without showing it the model's own position (that position must first cite lines that exist on disk), and `run_inquiry`, which runs one read-only collector per folder in parallel. Every quote either returns is checked on disk.

## Model providers

| Kind | Providers | Notes |
| :--- | :--- | :--- |
| Subscription CLIs | `claude-cli` (default), `agy-cli`, `gemini-cli`, `codex-cli` | Uses a CLI you are already signed in to |
| Direct APIs | `anthropic`, `gemini`, `openai` | Needs an API key; `openai` also works with any compatible server through `CODEBOX_BASE_URL`, such as a local `llama.cpp` |
| Desktop bridge | `bridge` | Hands each turn to a desktop chat app through a local HTTP endpoint; `scripts/codebox-neon` sets this up for the Gemini app on macOS |

## Sessions and traces

Interactive sessions are recorded as JSONL traces, with secrets scrubbed before anything reaches disk. The trace keeps the full output of each tool call even when the model was only shown a truncated version, so a session can be reviewed exactly as it happened.

While a session runs, its trace stays in `~/.local/share/codebox-rig/active/`. When it ends, the trace is compressed and moved to `codebox-rig/sessions/` in Dropbox, with a small metadata file beside it. Dropbox is found automatically, and without it traces go to a local archive capped at 100 MB. `scripts/sync-dropbox-storage.sh` sweeps up anything left behind and, on macOS, makes the archives online-only so they take no local disk space. The metadata files stay local, so `codebox-rig sessions list` works offline.

A noteworthy turn can be promoted into the failure ledger (`codebox-rig sessions promote`, or `/capsule` inside a session), where it becomes a test case for the evaluation suite.

## Getting started

You need a Rust toolchain, plus either a model CLI you're signed in to or an API key.

```bash
cargo build --release
./target/release/codebox-rig                       # interactive session in the current folder
./target/release/codebox-rig --project-dir ~/code/app --mode readonly
./target/release/codebox-rig --provider anthropic --model sonnet
./target/release/codebox-rig -p "Find all callers of processBlock" --json --trace-out trace.jsonl
```

The last form runs one request headless and is what the evaluation suite calls; it goes through the same agent loop as an interactive session. Inside the terminal UI, `/help` lists the commands, `/mode` switches between read-only and write, and `/restart` rebuilds the binary and reopens the session with its history intact.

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

## Tests

```bash
cargo xtask check-boundaries
cargo test --workspace
cd eval-train && python3 -m pytest -q tests
```

`tests/test_import_polyglot.py` needs `POLYGLOT_DIR` set to a checkout of the Aider polyglot benchmark; without it, add `--ignore=tests/test_import_polyglot.py`.

`scripts/tui-check.sh` drives the terminal UI inside a detached `tmux` session and prints the screen as text, which makes UI changes checkable from a script.
