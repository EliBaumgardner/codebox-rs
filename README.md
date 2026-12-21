<div align="center">

# CodeBox

**An AI coding agent that follows your C++ project's rules.**

CodeBox lets an AI model work in an existing C++ repository. It gives the model tools to read, search and edit the code, checks every edit against the project's rules, and records the whole session so you can review what it did.

![Rust 1.97](https://img.shields.io/badge/Rust_1.97-1f2328?style=for-the-badge&logo=rust&logoColor=white)
![macOS · Linux](https://img.shields.io/badge/macOS_·_Linux-1f2328?style=for-the-badge)

[What it is](#what-it-is) · [What it contains](#what-it-contains) · [Building](#building) · [Using it](#using-it) · [Documentation](#documentation)

</div>

---

## What it is

A coding agent is a program that passes your request to an AI model and lets the model act on a code repository: open files, search them, edit them and run commands. CodeBox is a coding agent built for C++ projects, written in Rust. It adds three things to the model's work:

- **Rules.** CodeBox first decides whether a request may change files at all. It checks each edit before saving it, for example that no code still calls a function the edit removes, and refuses an edit that fails. After the edit it runs the project's C++ checks and sends any failure back to the model to fix.
- **C++ tools.** The model can look up a C++ name and get its definition, signature, uses and compiler errors, instead of reading files line by line. With the [CodeBox refactoring commands](https://github.com/EliBaumgardner/CodeBox) installed, it can also move code into a new function or fold a function back into its callers.
- **Recordings.** Every session is saved as a trace: each request, tool call and file change, in order. A trace shows afterwards what the model read and why it made each change.

It works with Anthropic, Google and OpenAI models, either through their APIs or through their own command-line programs.

## What it contains

| Folder | What it holds |
|---|---|
| `crates/codebox-cli` | the `codebox-rig` program: the terminal interface, one-shot prompts and the `gates` command |
| `crates/codebox-rig-adapter` | the agent itself: model connections, tools, rules applied to each turn, and recordings |
| `crates/codebox-runtime` | the decisions about each request: whether it may write, and which checks apply |
| `crates/codebox-guardrails` | the checks on tool calls and file changes |
| `crates/codebox-cxx` | the C++ code analysis |
| `crates/codebox-bridge-mcp` | a small server that lets a desktop chat app hand CodeBox its replies |
| `xtask` | a check that only `codebox-rig-adapter` uses [Rig](https://github.com/0xPlaygrounds/rig), the agent library CodeBox is built on |
| `scripts/` | launch and maintenance scripts for the maintainer's machines |
| `docs/` | the guides to the design, operation and evaluation |
| `project/`, `eval-train/` | the current state of the project and the evaluation work behind it |

## Building

Needs macOS or Linux and Rust 1.97 or later, installed with [rustup](https://rustup.rs).

```bash
git clone https://github.com/EliBaumgardner/codebox-rs.git
cd codebox-rs
cargo build --bin codebox-rig
```

The program is then at `target/debug/codebox-rig`. To run the tests:

```bash
cargo test --workspace
```

## Using it

**1. Choose a model.** Pass `--provider` and, if you want a model other than the provider's default, `--model`.

| `--provider` | What it needs |
|---|---|
| `anthropic` | `ANTHROPIC_API_KEY` set in your shell |
| `gemini` | `GEMINI_API_KEY` set in your shell |
| `openai` | `OPENAI_API_KEY` set in your shell. To use any other service that accepts OpenAI requests, such as a model on your own machine, also set `CODEBOX_BASE_URL` to its address. |
| `claude-cli`, `codex-cli`, `gemini-cli`, `agy-cli` | that company's command-line program installed and signed in |

**2. Start it in your project.** `--mode readonly` lets the model read but never change files, which is the safe way to start:

```bash
target/debug/codebox-rig --provider anthropic --mode readonly --project-dir /path/to/your/project
```

This opens a terminal interface. Type a request; `/help` lists the commands, and `/mode` switches between `readonly` and `write`. Use `--mode write` only in a copy of the repository you are prepared to have changed.

**3. Or run one request and exit.** `-p` takes the request, `--json` prints the result as JSON, and `--trace-out` saves the recording to a file:

```bash
target/debug/codebox-rig --provider anthropic --mode readonly --project-dir /path/to/your/project \
  -p "Find the callers of processBlock" --json --trace-out trace.jsonl
```

**Your project's instructions.** CodeBox gives the model the instructions in `CLAUDE.md`, `.claude/CLAUDE.md` and `AGENTS.md`, from the repository's root down to the folder it works in.

**Recordings.** Sessions in the terminal interface are saved under `~/.local/share/codebox-rig/active/`. They can contain your code and anything you typed, so read one before sharing it.

`codebox-rig --help` lists every option, and `codebox-rig <command> --help` explains each command.

## Documentation

1. [System map](docs/ARCHITECTURE.md) shows the parts a request passes through, from the terminal to the model and back, and where each part's code is.
2. [Architecture by question](docs/architecture/README.md) starts from a question, such as why an edit was blocked, and leads to the code that decides it.
3. [Operating CodeBox](docs/operations/README.md) covers running it day to day: choosing a model, recovering a session, reading a recording and changing the checks.
4. [How a change is evaluated](docs/EVALUATION_METHODOLOGY.md) explains how a change to CodeBox is measured before it is kept.
5. [Current state](project/state.md) records what is installed and the latest measurements.
6. [Engineering procedures](AGENT_PROCEDURES.md) are the steps for changing CodeBox itself, with the checks to run before a commit.
