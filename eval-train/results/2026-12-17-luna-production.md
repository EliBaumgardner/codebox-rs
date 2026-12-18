# Luna Low delivery on the installed production harness

December 17, 2026. **FrameClock passed with a saved edit.** The [new test setup](../guide/luna-production.md) used the sequence 1 production executable, SHA-256 beginning `a401d918`, with GPT-6 Luna Low through CLI 0.178.0 and the state-aware adapter. The installed executable, launcher and everyday model were unchanged. [Aggregate evidence](2026-12-17-luna-production.json).

## Evidence

The evaluator run is `~/runs/luna-delivery.7SsXIyp4`. The operator verified the active hash, managed state and signed release. The initial preflight used the release JSON encoding for a task fingerprint. It stopped before dispatch. Recomputing with the fixture's own campaign encoding matched the frozen task digest. The verified controller then froze the one-task plan beginning `54df30b6`. No earlier trial was replaced.

- **Live check.** The exposed FrameClock repair requires callbacks to preserve state, respect immediate removal and defer additions. In `frame-clock/trials/frame_clock.0.A`, the first request had no changed paths. The first response ordered four reads, an edit and the public shell check. The second request identified `frame_clock.hpp` as changed and the response finished with no more operations. Both `verifier.log` and `regrade.log` recorded “example completed” and “check completed”. A separate receipt replay checked the submission and grade again. Two calls used 16,443 and 18,186 reported tokens, totaling 34,629 in 26.093 solver seconds. No clarification was required.
- **Scripted recovery.** A separate isolated replay fed the same binary an empty initial action list with misleading tool markup in the text. The worker issued one clarification without applying the embedded write. Replaying the saved repair and follow-up produced the authorized change and a passing grade. A second control returned two empty lists. It stopped after one clarification, changed nothing and received `missing_edit`. Both checks used synthetic usage. They add no model observations.
- **Panel binding.** The first controller export omitted the C++ fixture sources. Canonical membership rejected the plan before any dispatch. The complete evaluator copy under `current` includes both fixture directories and the decision log. `bound-plan/plan.json` beginning `d586c1b9` passed frozen-plan verification against the same signed executable. This is a planning check. All 432 assignments remain unstarted.

The [earlier development comparison](../guide/paired-result.md) found no missing edits in 144 revised attempts, but 26 wrong edits, five declining families and 45.2% more reported tokens. This single new result confirms wiring only. It cannot establish a new accuracy rate, solve the [loader grader gap](2026-12-17-required-edit.md), or reopen the [live search hold](2026-12-17-luna-validation.md).

## Implementation and checks

- `drive_luna_production.py` and `luna/production.py` bind the signed release and run a single isolated repair or freeze a separate panel.
- `luna/cli_study.py` selects the shared repair protocol and applies the configured cap to the clarification. `advance_luna.py` reuses the same plan builder. `luna/recovery.py` selects that delivery mode on exposed diagnostics.
- `luna/cli_host.py` pins the prompt dependency and encodes typed replies. `paired/delivery.py` verifies the observed envelope, state and prompt against the stored request.
- `eval_suite/campaign.py` pins delivery in native plans. `rrsi/transport.py` and `luna/report.py` audit the new evidence. The checks stay outside the production binary.
- `tests/test_luna_production.py` covers signed release identity, drift, ordinary copies, the native route, malformed messages, embedded calls, token boundaries and altered state.

All 397 workspace tests passed. Boundaries passed. Both Clippy checks passed with warnings. A Python-only shell initially lacked Cargo and the imported Rust exercise failed. With the PC Rust environment restored, all 350 evaluator tests passed.
