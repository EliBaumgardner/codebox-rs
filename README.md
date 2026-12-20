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

## Provider selection

Choose a backend with `--provider` and a model with `--model`. The API routes are `openai`, `anthropic` and `gemini`. A custom `CODEBOX_BASE_URL` can select an OpenAI-compatible endpoint. CLI routes are `claude-cli`, `codex-cli`, `agy-cli` and `gemini-cli`. These require their own signed-in client. The [desktop bridge](docs/BRIDGE_NEON_PROMPT.md) uses a local reply transport.

## Workspace and traces

The harness reads project instructions and applies configured checks to tool requests, changes and final responses. `gates` runs C++ checks, `sessions` manages recordings, `ledger` preserves failure cases and `workflow` operates multi-stage tasks. Use `--help` on the corresponding command for arguments.

Interactive traces start under `~/.local/share/codebox-rig/active/`. Review recordings for sensitive data before sharing. Keep private workspaces, transcripts, test answers and credentials outside source control.

## Recovering local evaluation output

On the Mac, check Dropbox when local trial directories are empty. The independent PC evaluator keeps separate run directories.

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
