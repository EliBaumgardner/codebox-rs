# codebox-rs

`codebox-rig` is a terminal coding agent written in Rust. You give it a repository and a request; it reads and searches the code, edits files, runs commands, and reports back. It grew out of work on a large C++ audio plugin, and most of what sets it apart from a generic agent is aimed at C++. It parses the code it edits, checks each edit before writing it, and records sessions so failures can be studied later.

It builds to a single binary with no Python or Node runtime behind it.

## How it is put together

People use "framework", "harness" and "runtime" loosely when they talk about agents. In this project each word names a separate piece of code with its own job.

**Framework: [`rig`](https://crates.io/crates/rig).** A third-party Rust library that supplies the building blocks for talking to language models: message and tool-call types, model clients, and streaming. It doesn't decide anything about how the agent behaves. `rig` is still pre-1.0 and its API changes between releases, so only one crate here is allowed to import it. `cargo xtask check-boundaries` fails the build if another crate does, which means a `rig` upgrade touches one crate instead of the whole workspace.

**Harness: `crates/codebox-rig-adapter`.** The harness runs the agent loop. It sends the conversation to the model, carries out the tool calls the model asks for, and feeds the results back until the turn is done. Guardrails are applied here, at the moment a tool call would change something on disk. The harness also holds the provider drivers (subscription CLIs, direct APIs and the desktop bridge), counts tokens, and writes the session record.

**Runtime: `crates/codebox-runtime`.** The runtime holds policy: what a given turn is allowed to do, rather than how it is carried out. A turn profile sets the kind of turn (chat, inquiry, analysis, code or deep), whether files may be written, whether work goes to subagents, and which guardrails are active. The harness reads the profile and enforces it. The runtime also owns the multi-stage workflow (analyze, review, propose, implement, verify), which pauses for approval between stages and saves its progress so it can be resumed.

The remaining crates sit beside these three:

- `crates/codebox-guardrails` holds the edit checks as plain functions with no model dependencies, so they can be tested alone or reused outside the agent.
- `crates/codebox-cxx` holds the language backends described below.
- `crates/codebox-cli` is the `codebox-rig` binary itself: the terminal UI, the line-based REPL, the headless runner and the subcommands.

## C++ support

A C++ parser ([`tree-sitter-cpp`](https://github.com/tree-sitter/tree-sitter-cpp)) is compiled into the binary, and files are parsed in parallel across cores. Two things use the parse tree:

- The design and readability checks walk the syntax tree instead of matching text. They flag functions over 80 lines, access sections reopened within a class, and the project-specific constructs the rules forbid. Results can be limited to the lines changed in the current turn, so old code doesn't bury new problems.
- Symbol lookup finds the function or class enclosing a given line, so a finding can be reported by name rather than by line number alone.

When the project is C++, the model gets two extra tools. `run_gates` runs those checks. `refactor_tool` runs the clang-based refactoring commands from [CodeBox](https://github.com/EliBaumgardner/CodeBox), which extract, inline, rename and rewrite code and rebuild the project to confirm the result compiles. A second backend can also run CodeBox's own gate scripts in place of the built-in scanner, and the `benchmark` subcommand times the two against each other. A `clangd` client for reference lookups is included in `codebox-cxx` but is not yet wired into the agent loop.

## Edit checks

The harness runs these checks after the model proposes an edit and before the file is written:

- **Permission mode.** In `readonly` mode, edit and shell tools aren't offered to the model at all, and any write that slips through is refused.
- **Moved code.** If an edit adds a new function whose body contains five or more lines that already existed elsewhere in the file, the code is being moved by hand. The model is told to use the extract tool instead.
- **Removed definitions.** If an edit deletes a C++ member function that is still referenced elsewhere in the project, the edit is sent back with the count of remaining references.
- **Split ownership.** When work is handed to a delegated agent, the delegate can't touch `Tests/` and the primary agent can't touch the source files it handed over. That keeps the code and the tests that judge it in different hands.

Each check returns one of three answers: allow, retry with a message (often naming the tool to use), or block. A refused edit comes back to the model as a tool result it can act on, so a refusal doesn't end the turn.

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
cd eval-train && PYTHONPATH=. python3 -m unittest discover -s tests
```

`scripts/tui-check.sh` drives the terminal UI inside a detached `tmux` session and prints the screen as text, which makes UI changes checkable from a script.
