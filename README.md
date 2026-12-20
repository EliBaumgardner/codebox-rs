# CodeBox

CodeBox runs a coding agent against an existing C++ repository. It gives the model tools to inspect and edit files, enforces project policy and records the work for review.

## Getting started

Use a Rust toolchain and a configured provider. To build a development binary without changing a managed release, run the following from the workspace root.

```sh
cargo build --bin codebox-rig
./target/debug/codebox-rig --help
./target/debug/codebox-rig --mode readonly --project-dir /path/to/project
```

For headless work add `-p "Find the callers of processBlock" --json --trace-out trace.jsonl`. Use `--mode write` only in an authorized workspace. The terminal provides `/help` and `/mode`. On the development PC follow the [operator guide](docs/REMOTE_DESKTOP_RUNBOOK.md) before building or changing an installation.

## System and evaluation

- [Architecture](docs/ARCHITECTURE.md) describes the runtime, Rig kernel, policy, tools and provider boundaries.
- [Current state](project/state.md) identifies the desktop executable, signed release, Luna bench and development-only features.
- [How to evaluate a change](docs/EVALUATION_METHODOLOGY.md) defines the objective, evidence and guards. [Current measurements](project/latest-results.md) distinguish detection, acceptance and live outcomes.
- [Project navigation](project/README.md) and [engineering procedures](AGENT_PROCEDURES.md) cover development and verification.

## Follow a repair

1. [Trace a request through the kernel](docs/architecture/repair.md).
2. [Find the evidence for a write](docs/operations/trace-review.md).
3. [Check the grade and handoff](eval-train/current/grading.md).
4. [Interpret the measurements](docs/evidence/README.md).

See the [evaluation operator index](docs/evaluation/README.md) for the commands and evidence behind each comparison.

## Provider selection

Choose a backend with `--provider` and a model with `--model`. The API routes are `openai`, `anthropic` and `gemini`. A custom `CODEBOX_BASE_URL` can select an OpenAI-compatible endpoint. CLI routes are `claude-cli`, `codex-cli`, `agy-cli` and `gemini-cli`. These require their own signed-in client. The [desktop bridge](docs/BRIDGE_NEON_PROMPT.md) uses a local reply transport.

## Workspace and traces

The harness reads project instructions and applies configured checks to tool requests, changes and final responses. `gates` runs C++ checks, `sessions` manages recordings, `ledger` preserves failure cases and `workflow` operates multi-stage tasks. Use `--help` on the corresponding command for arguments.

Interactive traces start under `~/.local/share/codebox-rig/active/`. Review recordings for sensitive data before sharing. Keep private workspaces, transcripts, test answers and credentials outside source control. See [archive recovery](docs/operations/storage.md).
