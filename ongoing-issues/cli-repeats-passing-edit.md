# CLI rewrites a passing repair until the deadline

- **Status** Open.
- **Priority** P1.
- **Confidence** Verified observation. Causal mechanism unconfirmed.
- **Found** December 16, 2026, development PC based on `9951f1e` with local changes.

## What happens

In duration_track.0.A2, step 4 passed the example. The agent rewrote the file through step 17 and timed out. The full step 4 and 17 edits each passed two clean independent grades. In port_wake.0.A2 the public test passed 15 times.

## Evidence

See the [CLI study](../eval-train/guide/luna-cli-results.md), PC evaluator directory `~/runs/luna-cli.IfvOKg2X/study/trials`, the corresponding `trace.jsonl`, `cli-*.json` and `result.json`. Run `python3 -m luna.cli_study audit study` in the archived controller. Source location `crates/codebox-rig-adapter/src/cli_driver.rs:783-824` contains “The message to answer”.

## What would settle it

Replay the rendered history with and without the repeated starter and check recognition of recent tool results. Include a deliberately incomplete repair that still needs revision after a visible pass. Test before changing the stopping policy.

## December 16 follow-up

The [new inventory](../eval-train/guide/luna-cli2.md) uses the current files and typed worker operations. The two earlier timeouts delivered files on targeted replay. A separate rate conversion assignment timed out. Keep the earlier trace and test whether edits after a visible pass resolve genuine defects before introducing an automatic stopping condition.
