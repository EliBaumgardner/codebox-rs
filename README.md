# codebox-rs

`codebox-rs` is a compiled, single-binary Rust coding-agent harness (`codebox-rig`) that unifies CodeBox's deterministic guardrails, C++ AST/LSP analysis, and decision-tree policy routing into a four-layer workspace (`rig 0.47` + `graph-flow 0.8.1` + `ratatui` + `tree-sitter-cpp`).

It runs the **exact same multi-turn agent loop** in interactive TUI sessions and headless `-p` benchmark runs (zero eval-to-prod skew), designed to **minimize token usage while preserving accuracy**. It coexists side-by-side with the legacy CodeBox hook setup and the Pydantic prototype so all engines can be compared without disrupting existing workflows.

## What It Can Do

- **Interactive Terminal UI (`ratatui` + `crossterm`) & Plain REPL**
  - Auto-expanding multi-line input box with context-aware `/` and `Tab` completion for commands, providers, models, directories, and bridge settings.
  - Text selection and clipboard editing in both the input box and transcript pane (`Shift+Arrows`, word selection with `Alt+Shift+Left/Right`, `Ctrl+A`, mouse click-and-drag, `Ctrl+C`/`X`/`V`, `Alt+C`/`X`/`V`, `Cmd+C`/`X`/`V`, bracketed paste, and selection delete/replace).
  - Live header counter for **session tokens used** and **context window usage** (`tok: ... | ctx: .../... (%)`), per-turn token metadata, and `/status` breakdowns (with exact provider counts or `~` estimates when a driver does not report usage).
  - In-session hot rebuild via `/restart`: recompiles `codebox-rig` and reopens on the new build while preserving conversation history, directory, provider, permission mode, bridge settings, and token counters.
- **Multi-Provider & Desktop Bridge Drivers**
  - **Subscription CLIs:** `claude-cli` (default: `sonnet`, `opus`, `haiku`), `agy-cli` (`gemini-4-hydrogen-*`, `carbon`, `argon`, Claude via `agy`), `gemini-cli`, and `codex-cli`.
  - **Desktop Bridge (`bridge`):** Exposes a localhost HTTP endpoint (`127.0.0.1:7878`) mirrored to `.codebox/bridge/{request,response}.json` with configurable macOS notification/command nudge hooks (`/bridge status|nudge|port|timeout|delay`), allowing desktop apps (e.g., Gemini `gemini-4-neon`) to serve as the reasoning engine.
  - **Direct APIs:** `anthropic`, `gemini`, and `openai` (or any OpenAI-compatible `CODEBOX_BASE_URL` such as local `llama.cpp`).
- **Explicit `PermissionMode` & Token-Aware Tooling**
  - **Always-mounted foundation tools:** `list_dir`, `find_files` (with macOS Spotlight `mdfind`), bounded `read_file` (default 120 lines), `search_files`, and `change_directory`.
  - **Permission-gated effectful tools:** `edit_file` and `run_shell` (with 8 KB head+tail model truncation while keeping full untruncated output in traces) are mounted only in `WorkspaceWrite` mode (`/mode readonly|write` or `--mode`).
  - **Project-conditional C++ backend tools:** `run_gates` and `refactor_tool` mount automatically in C/C++ repositories, powered by native Rust `tree-sitter-cpp` + `rayon` (`NativeCxxBackend`), async `clangd` LSP, or legacy `CodeBox` subprocess wrappers.
- **Deterministic Pre-Edit Guardrails**
  - `MovedBlockCheck` (flags manual code relocation instead of refactor tools), `OrphanedCallerCheck` (blocks removing C++ definitions with live callers), `TestsDelegationGuard` (prevents delegate edits to `Tests/`), and `TurnDiffTracker` (`--touched-lines` scoping).
- **Session Recording, Archiving & Failure-Capsule Ledger**
  - Secret-scrubbed `RunTrace` JSONL recording (ATIF-compatible) with automatic archiving to Dropbox or a bounded local archive (`codebox-rig sessions list|show --full|promote|sync`).
  - Append-only failure-capsule ledger (`/capsule <subject> <cause>` or `codebox-rig ledger record|list`) feeding the decoupled Python evaluation & evolution suite (`eval-train/`).
- **Persisted Outer Workflows (`graph-flow`)**
  - Five-stage workflows saved under `.codebox/workflows/<run_id>.json` with human approval gates (`codebox-rig workflow start|resume|status`).

## Quick Start

```bash
# Build release binary
cargo build --release --bin codebox-rig

# Launch interactive TUI (defaults to claude-cli / sonnet in current directory)
./target/release/codebox-rig

# Launch with a specific provider, model, permission mode, or directory
./target/release/codebox-rig --provider bridge --model gemini-4-neon --mode readonly --project-dir /path/to/repo

# Headless single-prompt run (JSON + RunTrace JSONL for Harbor/evals)
./target/release/codebox-rig -p "Find all callers of processBlock" --json --trace-out /tmp/trace.jsonl

# Run C++ design-rules & readability gates or benchmark native vs. subprocess gates
./target/release/codebox-rig gates --backend native-cxx
./target/release/codebox-rig benchmark

# Review or promote recorded sessions
./target/release/codebox-rig sessions list
./target/release/codebox-rig sessions show <session-id> --full
```

Inside the TUI, type `/` or press `Tab` to browse commands (`/cd`, `/mode`, `/provider`, `/bridge`, `/sessions`, `/capsule`, `/gates`, `/status`, `/clear`, `/help`, `/restart`, `/exit`).

## Workspace Layout

| Crate / Directory | Role |
| :--- | :--- |
| `crates/codebox-guardrails/` | Pure deterministic guardrails (`GuardVerdict`, `TurnDiffTracker`, `MovedBlockCheck`, `OrphanedCallerCheck`, `TestsDelegationGuard`). Zero `rig-*` deps. |
| `crates/codebox-rig-adapter/` | Fenced Layer 1 adapter isolating `rig 0.47`, multi-turn agent loop, CLI/bridge/API drivers, token/context accounting, `SessionStore`, and `FailureLedger`. |
| `crates/codebox-runtime/` | Policy runtime: `TurnProfile`, `PermissionMode`, `BlindPositionLedger` with on-disk quote verification, and `graph-flow` outer workflows. |
| `crates/codebox-cxx/` | `LanguageBackend` trait: native `tree-sitter-cpp` + `rayon` scanner, async `clangd` LSP client, `SubprocessCodeBoxBackend`, and `PythonAstBackend`. |
| `crates/codebox-cli/` | `codebox-rig` binary: native `ratatui` TUI, plain REPL, headless runner, gates/benchmark/workflow/ledger/sessions subcommands. |
| `xtask/` | Workspace boundary linter (`cargo xtask check-boundaries`) enforcing that pre-1.0 `rig-*` crates stay fenced inside `codebox-rig-adapter`. |
| `eval-train/` | Decoupled 3-level / 5-pillar Python evaluation and optimization suite (Harbor tasks, functional/architecture suites, GEPA, RRSI). |

## Engine Switchability (`CODEBOX_ENGINE`)

Use `scripts/codebox-switch.sh` or set `CODEBOX_ENGINE`:
- `CODEBOX_ENGINE=legacy` (default): invokes existing `claude` + `CodeBox` 5-hook layer untouched.
- `CODEBOX_ENGINE=rust` (or invoke `target/release/codebox-rig` directly): runs the Rust harness.
- `CODEBOX_ENGINE=pydantic`: dispatches to the archived Pydantic prototype arm.

## Verification & Testing

```bash
cargo xtask check-boundaries
cargo test --workspace
cargo build --release --bin codebox-rig
cd eval-train && PYTHONPATH=. python3 -m unittest discover -s tests -v
```

### Testing TUI Changes from a Running Session

- `scripts/tui-check.sh` builds `codebox-rig`, runs it in a detached tmux terminal, types into it, and prints the screen as text with the cursor position (e.g. `scripts/tui-check.sh --width 80 --height 30 --text "a long prompt ..." --keys "BSpace Enter"`). Run with `--help` for all options. It runs with `CODEBOX_PROVIDER=claude-cli` in a temp folder, leaving any live bridge session untouched.
- `cargo test -p codebox-cli` includes render and interaction tests using `ratatui::backend::TestBackend`.
- `/restart` in the TUI rebuilds `codebox-rig` and reopens on the new build without losing the session. A failed build keeps you on the running build with compiler output shown.
- The TUI warns at startup whenever the running binary is older than the sources under `crates/`.

## Documentation

- **[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)** — Living post-implementation architectural overview.
- **[`docs/EVALUATION_IMPLEMENTATION_PLAN.md`](docs/EVALUATION_IMPLEMENTATION_PLAN.md)** — Phase A–E plan for runtime wiring, failure-capsule ledger, `SequenceTree` Harbor corpus, and two-speed realignment.
- **[`docs/INTEGRATION_AND_EVAL_ROADMAP.md`](docs/INTEGRATION_AND_EVAL_ROADMAP.md)** — Active evaluation changes, runtime integration audit, and open design explorations.
- **[`docs/EVALUATION_METHODOLOGY.md`](docs/EVALUATION_METHODOLOGY.md)** — Standing scientific evaluation, anti-Goodhart interpretation, and regression protocol.
- **[`docs/EVALUATION_AND_TRAINING.md`](docs/EVALUATION_AND_TRAINING.md)** — 5-pillar scientific evaluation, Harbor/Inspect AI, GEPA, RRSI, and RLVR procedures.
- **[`docs/FUTURE_AVENUES.md`](docs/FUTURE_AVENUES.md)** — Exploration log for future directions and open research discussions.
- **[`docs/archive/IMPLEMENTATION_PLAN_COMPLETED.md`](docs/archive/IMPLEMENTATION_PLAN_COMPLETED.md)** — Archived original migration plan.
- **[`docs/visual-aids/architecture-docs.pdf`](docs/visual-aids/architecture-docs.pdf)** — Interactive 8-page architecture reference PDF.
