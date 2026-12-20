# Engineering procedures

## Before starting

Read [project navigation](project/README.md), check Git status and trace the relevant [system component](docs/ARCHITECTURE.md) from its real entry point. Check [open issues](ongoing-issues/README.md) for that component. Preserve authorized work in progress. The PC is the writer and the Mac is the recovery copy. Keep credentials, private work and signing authority outside the worker.

Start from the user's actual C++ problem. Trace ownership, data flow, tool effects and constraints. On correction identify the missed evidence or wrong principle and fix the point where it should have guided the work. Recover historical reasoning only for the specific conflict.

## Evidence before claims

Read the implementation and representative requests. Reproduce the failure and a control. A behavioral claim needs an observed run on the applicable route. Distinguish code inspection, scripted observations, live measurements and uncertainty. Cite the relevant path and symbol. Check labels and thresholds before accepting a result. Do not expose secrets.

For evaluation work, follow the [method](docs/EVALUATION_METHODOLOGY.md) and [execution checklist](eval-train/EVALUATION_PLAYBOOK.md). Keep original grades, costs and adverse evidence. A failed design requires diagnosis and further work within scope. Never weaken a safety rule to pass a test. Use [promotion](eval-train/current/promotion.md) for a separately authorized release.

## Framework first

Name the mechanic. Inspect the locked Rig sources including the harness plugin guide and changelog, then workspace dependencies and maintained alternatives. Use an existing extension point wherever possible. Record what was searched, what is missing and why any additional mechanism is required. Measure any replacement on identical work with an unchanged control. Check dependency boundaries with `cargo xtask check-boundaries`.

| Mechanic | Extension point |
|---|---|
| Loop and request construction | Rig agent plugin, preparation systems and prompt sections |
| Permission and preview | Gate decision or hold before a tool effect |
| Result editing and turn checks | Review systems and turn outcomes |
| Tools, provider and identity | Registered tools, model connector and session resources |
| Context management | Request fitting, compaction and versioned read references |
| Session and interfaces | Harness services, session store, headless and terminal front ends |

Compose plugins in [add_harness](crates/codebox-rig-adapter/src/kernel_run.rs). Keep policy, decision trees, flow and ledger in the in-process runtime. Use the project's measured trees and flow definitions. Confirm each prompt, tool and stop decision on the live path. Preserve trace names consumed by the evaluator. Scripted tests use mocked decisions and isolated workspaces.

## Instructions to a model

Name the action, object, exact observation and latest user turn. Distinguish tool results from user instructions. Read the text literally and check the response it would elicit. A replacement reply must answer the original message. Keep the motivating failure and a successful control.

## One contract for every model transport

The shared driver owns the loop. Each backend declares continuity, flags, structured output, tool handling, capabilities and metering. Test the first full turn, subsequent deltas with session identity, full-history fallback, malformed output and failure paths on every applicable backend. Check actual resumed and full-history step counts. Preserve comparable call records and report unavailable fields. Keep secrets out of command output and logs.

## Decision values are measured, not chosen

Use labeled examples on both sides of each decision. Freeze the selection criterion before scoring. Split by lineage before tuning, sweep development values, measure repeat noise and score the sealed split only once. Preserve dataset, version, split and result. A bundled tree needs a case for every possible final action, two development runs and a final test recorded in `crates/codebox-rig-adapter/trees/probes/<id>.runs.tsv`. Use `codebox-tree eval run` on a scratch copy and confirm the live behavior on a failure and a control.

## Logging an issue

Record unresolved faults in the [issue register](ongoing-issues/README.md) with the evidence and the check that would close them. Verify existing observations before relying on them. Update affected documentation with the code. Use relative links and verify them in a clean checkout. Follow [the record procedure](project/README.md#updating-the-record) for evaluation evidence.

## Verifying a change

Check free space before linking. On the PC load the Cargo environment, activate the evaluator environment and set `POLYGLOT_DIR` to the pinned fixture. Install the optional acceptance dependencies only in a dedicated environment for the applicable offline tools. Keep Cargo overrides scoped to Rust commands. If linking externally, expose the repository scripts under the target for bridge discovery. Unset `CARGO_TARGET_DIR` before pytest.

```sh
cargo test --workspace
cargo xtask check-boundaries
cargo clippy -p codebox-guardrails -p codebox-runtime -p codebox-cxx -p codebox-rig-adapter --all-targets
cargo clippy -p codebox-cli --all-targets
cargo fmt --all --check
python3 -m pytest -q scripts/tests
(cd eval-train && python3 -m pytest -q tests)
python3 scripts/results.py --check
python3 -B scripts/evaluation-context.py --check
```

For runtime changes also check an authorized turn and its trace in a scratch project. Report what changed, what passed, what remains uncertain and any outstanding issues.
