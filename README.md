# codebox-rs

`codebox-rig` is a coding agent that runs in your terminal. You point it at a repository and ask for changes; it reads and searches the code, edits files and runs commands, while checking each edit before it lands. It was built for working on a C++ audio plugin, so it also understands C++ code structure.

It's written in Rust and builds to a single binary.

## Why

General-purpose coding agents make the same mistakes on large C++ codebases: they move code by hand, delete functions that are still called, and wander through files they don't need. `codebox-rig` guards against those mistakes in code rather than in the prompt, and keeps a full record of every session so failures can be studied and fixed.

## Getting started

You need Rust, plus either a model CLI you're signed in to (Claude Code by default) or an API key.

```bash
cargo build --release
./target/release/codebox-rig
```

This opens an interactive session in the current folder. Type a request, or `/help` for the commands.

Useful options:

- `--project-dir <path>` sets the repository to work in.
- `--mode readonly` lets the agent read and search but not edit or run commands.
- `--provider` and `--model` choose the model, for example `--provider anthropic --model sonnet`.
- `-p "<request>"` runs one request without the interactive screen.

## Sessions

Every session is recorded with secrets removed. When it ends, the record is compressed and stored in Dropbox if Dropbox is installed, or in a local folder otherwise. `codebox-rig sessions list` and `codebox-rig sessions show <id>` let you look back at them.

## Project layout

- `crates/` holds the Rust code: the command-line app, the agent loop and model connections, the edit checks, and the C++ analysis.
- `eval-train/` holds the evaluation suite, which runs the agent on real past changes and grades the results with the project's own tests.
- `scripts/` holds helper scripts, such as the Dropbox sync.

## Tests

```bash
cargo test --workspace
```
