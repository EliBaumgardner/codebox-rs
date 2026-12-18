# CLI turns ended without requesting worker tools

- **Status** Open.
- **Priority** P1.
- **Confidence** Verified observation. Causal mechanism unconfirmed.
- **Found** December 16, 2026, development PC based on `9951f1e` with local changes.

## What happens

The two identical CodeBox arms disagreed on six of ten complete pairs. Every disagreement was a pass and a missing edit. All six missing edits were routed to chat. Five traces contain no action and one only loaded the tools. The model reported it could not find the tools. The evidence does not identify the cause.

## Evidence

See the [CLI study](../eval-train/guide/luna-cli-results.md), PC evaluator directory `~/runs/luna-cli.IfvOKg2X/study/trials`, the corresponding `trace.jsonl`, `cli-*.json` and `result.json`. Run `python3 -m luna.cli_study audit study` in the archived controller. Source location `crates/codebox-rig-adapter/src/kernel_session.rs:57,186-189` contains “load_tools”.

## What would settle it

Capture the exact rendered catalog and the requested tools on port_wake and script_owner. Compare with the successful copy. Verify ordinary chat and edit routing under an unchanged binary before changing the policy.

## December 16 follow-up

The [new CLI inventory](../eval-train/guide/luna-cli2.md) recorded a code route and an offered write operation for all 34 missing CodeBox submissions. Investigate the model ending without an operation even with a valid catalog. The initial loading fault no longer explains these misses.

## December 17 native block

The [four identical FrameClock attempts](../eval-train/results/2026-12-17-luna-branches.md) all offered the same ten tool names. In both missing edits the first top-level operation list was empty. One placed an action list inside text. The same shape occurred in six of 34 archived missing CodeBox edits. Preserve the typed-operation boundary. Compare correctly saved and verified work on independent families before changing the delivery route. A drafted operation inside prose cannot authorize an edit.
