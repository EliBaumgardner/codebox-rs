# Verification by change

Run from the repository root on the PC. Start with `df -h .`. A development build keeps the release path separate.

```sh
source "$HOME/.cargo/env"
cargo build --bin codebox-rig
target/debug/codebox-rig --help
cargo xtask check-boundaries
```

| Change | Focused check |
|---|---|
| Gate or feedback order | `cargo test -p codebox-rig-adapter --test kernel_guardrails` |
| Tool availability | `cargo test -p codebox-rig-adapter --test kernel_session` |
| Project decisions | `cargo test -p codebox-runtime --test flow_harness` |
| Documentation | `python3 -m pytest -q scripts/tests` in the test environment |
| Provider transport | From eval-train, `python3 -B -m rrsi.route_checks ../target/debug/codebox-rig` on Linux |

For the evaluator suite, activate `$HOME/.local/share/codebox-venv/bin/activate` with `source`. Set `POLYGLOT_DIR` to `$HOME/.local/share/codebox-fixtures/polyglot-7e0611e` and unset `CARGO_TARGET_DIR`. Check [optional dependencies](../../eval-train/pyproject.toml) before interpreting skipped coverage.

Follow with the [full verification commands](../../AGENT_PROCEDURES.md#verifying-a-change). A scripted transport test proves the exercised path. It makes no claim about live model performance.

[Operations](README.md), [Open issues](../../ongoing-issues/README.md)
