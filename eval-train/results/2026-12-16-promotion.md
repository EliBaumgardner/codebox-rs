# First CodeBox production promotion, December 16, 2026

**Promoted on December 16 at 15:49:30 Eastern.** The owner approved the parser change with the existing Luau limitation recorded. All five stages are complete. New launches of CodeBox on the PC use the reviewed candidate. The previous executable remains the rollback target. The Luna adapter and automated search remain on hold.

## Stage five deployment

- The evaluator signed the exact [review packet](2026-12-16-promotion.json) decision with the two unchanged macro failures disclosed. The installer checked the signature, current production hash and sequence before switching. The live executable is `a401d9187127ecb23bd65b50e0e6a3a823a560b60b466e83bdb3b66cc1eea294`.
- The operator signature verified independently. The installed record and the evaluator's signed JSON were byte-identical. The decision digest is `aa032f9a769c7c0624ebdd3fd7e7272f1de14685aebe3266b482e2618976df55`. The PC event is `~/.local/share/codebox-releases/history/1797454170804000621-promoted.json`.
- After installation, the normal PC launcher and the direct executable both accepted `void run(int n = {});` and `void run(int n = 0);`. Both rejected a valid default followed by `int invalid = ;`. The retained executable still rejected the legal empty default and passed the two controls.
- The installed sequence is 1. The candidate slot is empty. The previous and reference hashes match the original binary. There is no pending recovery. Rollback was rehearsed in isolation. The live release was left in place.

## Original review before approval

**Stage five was pending at initial review.** The incumbent remained live. The evaluator created an [unsigned review packet](2026-12-16-promotion.json). The recommendation was to accept the narrow parser correction and track the [remaining attribute issue](../../ongoing-issues/macro-attributes-block-native-syntax.md) separately. No production authorization was issued.

## How this followed the Luna studies

The [baseline](../../eval-train/guide/luna-cli2.md) gave plain CLI 118 passes in 144 attempts and two unchanged CodeBox arms 206 passes in 288 attempts. All arms used the same 48 C++ tasks. The [separate adapter comparison](../../eval-train/guide/paired-result.md) gave the original adapter 99/144 and the revision 118/144. The two 118 totals come from different experiments. They do not establish equivalence.

The paired evaluator detected a 13.2 percentage point gain. Reported tokens rose 45.2%, both arms crossed the reference budget three times and five families declined. That change stayed on hold. The parser pilot exercised the [five-stage release procedure](../../eval-train/guide/promotion.md) on a correction that two compilers could verify directly. The adapter's accuracy gain contributed no evidence to the parser decision.

## What a C++ engineer would see

In a recorded Luna Low repair, the header for `save_switch.0.A2` included a valid empty default argument. CodeBox rejected the syntax. The [change](empty-default.patch) accepts the missing type reported by tree-sitter-cpp 0.23.4 only in an empty parameter initializer with both braces and the exact expected parent nodes. Adjacent syntax errors still fail. This change was already present in the working source. The pilot isolates it from the installed release.

## Evidence for this executable

| Stage | Inputs | False rejections fixed | Malformed sources still rejected | Existing failures |
|---|---:|---:|---:|---:|
| Development | 5 | 1 | 3 | 0 |
| Validation | 9 | 3 | 5 | 0 |
| Confirmation | 12 | 6 | 5 | 0 |
| Canary | 11 | 2 | 4 | 2 |
| Total | 37 | 12 | 17 | 2 |

Both C++20 compilers agreed on all 37 labels. Each binary produced stable verdicts over three repeats. The syntax check agreed with the compilers on 23/37 inputs before and 35/37 after. The panel deliberately targets one bug. It cannot estimate production accuracy or the effect on Luna. All 48 additional repaired workspaces retained their three gate verdicts. Those are regression checks on saved solutions. No model calls were made for this pilot.

The raw Luau header failed in the first canary. We added diagnostic controls and retained that failure. In both releases, explicitly spelling the defaults alone still fails. Expanding only the attribute macros with compiler-agreed text makes the candidate pass. Expanding the macros and spelling the defaults makes both pass. The two failing rows share this cause. The expanded matrix is diagnostic evidence collected after seeing the failure. It is unsuitable as an untouched model holdout.

The PC launcher exercised the candidate in a private mount. The launcher before and after returned the same incumbent behavior. An isolated signed installation switched to the candidate and rolled back. An injected post-install failure also restored the incumbent hash. No live user sessions were routed to the candidate. The first automated evidence replay halted when JSON serialization reordered keys. Sorting by case ID restored exact replay. A test covers that round trip.

## Verification and storage

The workspace reported 376 Rust tests passed. Boundaries passed. Both Clippy invocations succeeded with existing warnings in the Rig adapter and CLI. The packet includes a 229-test Python run. The final full run passed 230 Python tests after adding a scripted model campaign from selection through private replay. The separate scripted test exercises the software only. The release checks require the Cargo environment even when invoked from Python.

The two releases use 168 MiB per account, about 336 MiB across the PC developer and evaluator stores. The original source snapshot and verification logs are retained under `~/.local/share/codebox-releases/sources/CANDIDATE_SHA256` on the PC. Temporary release caches were removed. The existing developer verification cache was left alone.

## Release identity

- The working source was based on `9951f1ea5fc927ad8cb01735fd39805d41fa7ad6` with local changes. The reverse-patched build reproduced the installed binary exactly.
- The original executable is `b1fb97435ed68af3c50606fa9bed5192799f37bbede2224410214379d8beddac`.
- The proposed executable is `a401d9187127ecb23bd65b50e0e6a3a823a560b60b466e83bdb3b66cc1eea294`.
- The evaluator record is `~/promotions/runs/empty-default.agDY4IK9/review.json`.
- The reviewed packet digest is `7aed503634f7ee3f73b85a30c05f3026bbfc6ac4afdd66d77f3871a2990c1d66`.
- An ordinary approval and an incorrect packet digest both failed verification. Only the exact decision covering the two existing macro findings can authorize this packet.

## Checking this release in a later session

1. Check the [later decisions](README.md) and the [PC log](../../eval-train/evaluation_decisions.json) under `pc-release-native-empty-default`. From the active PC checkout, run `cd eval-train && python3 -m promotion.install status`. Verify the live hash, candidate, sequence and pending recovery state.
2. Compare the operator record with this packet. Its digest is computed from canonical JSON using `promotion.common.fingerprint`. The two macro failures count in the 37 observations. The packet records nine scored canary cases and two exceptions, eleven total.
3. The original review packet remains unsigned and records the pre-deployment state. The separate signed release record and installation event establish deployment. Do not replay the original approval. If the live hash differs, inspect subsequent events and the latest decision before acting. Changed binaries, policy or evidence require fresh review.
4. Keep the Luna adapter blocked until cost, declining families and independent confirmation are resolved. Automated search remains subject to its own readiness checks.
