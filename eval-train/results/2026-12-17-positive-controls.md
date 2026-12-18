# Can the evaluator recognize a known improvement?

December 17, 2026. **Keep the incumbent.** A controlled five-point gain can reach an inherited research finalist. On the unchanged Luna records a similar synthetic improvement usually failed the paired test, even before validation. A rounding error also suppressed an exact five-point result at the final strategy comparison. The correction passed tests above, below and at the boundary. This was a separate defect from the low detection rate.

[Protocol](../guide/positive-controls.md), [aggregate evidence](2026-12-17-positive-controls.json), [operating procedure](../guide/rrsi.md) and [previous live round](2026-12-17-round-one.md). Active PC working tree based on 9951f1e. The aggregate identifies the controller, inputs and protocol by digest. There was no provider inference, private work, change of search parent or release action.

## What the historical comparison actually supports

The earlier state-aware adapter improved functional passes from 99 to 118 of 144. That result reproduces. The paired test gave p = 0.002220 at its first planned look. The stronger outcome requires both an answer and a successful independent check, including the supplemental loader check. It gives **94 versus 111 verified deliveries**, 11 lost passes instead of seven, and p = 0.010086 against the first-look threshold of 0.01. The quality statistic alone requests another look under the original schedule. The extra spend and reference overruns remain disqualifying. The original run stays closed, with 288 assignments unstarted. This retrospective outcome was defined after the original run and cannot support a new confirmatory claim.

In the paired archive under /home/evaluator/runs/luna-paired.bNyMYdB6/study/trials, ten functional passes lacked complete handoffs. Two more failed the loader supplement. In analysis_handoff.1.old/submission/deliver.cpp:12 the callback captures `[weak_state, request, index]`. Line 22 stores samples in the captured request. Resetting the current pointer cannot free that data while those callbacks remain. In analysis_handoff.1.new/submission/deliver.cpp:51 the loop appends successful samples before seeing a later failure. Line 58 publishes the partially filled result. Both passed the original checks. The [supplement](../luna/lifetime.py) exercised both behaviors in isolated builds. This check does not establish absence of other defects.

The initial archive replay stopped on empty output. At luna-paired.bNyMYdB6/luna/cli_study.py:233 the original controller stops at `if spent >= 200000:` before another dispatch. The stopped cases were ResponseArgs, MappingHistory and ConsoleCalls. The three empty files accompany 202,675, 203,730 and 202,427 known tokens and matched grade logs. MappingHistory passed functionally. None delivered an answer. The new archive reader checks these conditions and retains the original evidence. Unexplained missing output blocks the diagnostic.

## A known gain with and without control variation

The historical inventory contains 432 assignments. The prior completeness rule leaves 45 families with two unchanged copies and three attempts each. Those copies verified 96 and 92 of 135. They differed in pass count on 26 families. A same-task passing submission existed for 36 of 39 and 40 of 43 non-passes respectively. We change only the stipulated outcomes on eligible slots and leave their recorded cost fixed. The witnesses establish that a working solution existed. They do not show a particular edit could generate it.

With an exact clone and no losses, seven extra passes on seven families gave p = 1/128. That cleared six decisions but fell short over twelve. The same seven passes on three families gave p = 1/8. Even fourteen gains grouped into five or six families fell short over six decisions. More repeat successes do not supply independent votes.

For the noisy control each draw swaps entire three-attempt records between unchanged arms independently by family. The second arm then receives a known increment relative to its own original record. The observed difference also includes the original control variation. Ten thousand draws per seed gave the following counts. Each cost column requires a quality signal and no increase in total tokens.

| Injected change per 135 | Decisions | Signals on seed 171201 | After cost | Signals on seed 171202 | After cost |
|---|---|---|---|---|---|
| None | 6 | 51 | 6 | 39 | 4 |
| Seven lost | 6 | 0 | 0 | 0 | 0 |
| Seven gained | 6 | 649 | 122 | 645 | 116 |
| Seven gained | 12 | 402 | 71 | 377 | 58 |
| Fourteen gained | 6 | 3,116 | 994 | 3,153 | 995 |

No draw was infeasible. The two 95 percent simulation intervals for detecting seven gains over six decisions were 6.02 to 6.99 percent and 5.99 to 6.95 percent. They quantify randomness in the swaps on these data. The seeds share the same tasks. Seven of 135 is about 5.19 points. Harm received an explicit harm signal only 513 and 517 times. Failure to nominate is much easier than proving a decline. The price comparison preserves correlations in the recorded arms, without charging for a new mechanism. These are conditional single comparisons. They are neither a full-search error estimate nor independent evidence of future performance.

## What the actual decision code did

[Scripted controls](../rrsi/control_paths.py) replace proposal, execution and measurement with fixed outcomes. They call the real evolution, validation, finalist lock, research comparison and lineage decisions in temporary storage. The diagnostic bypasses entry and uses synthetic task labels and scripted ablation. It cannot grant qualification or prove a live dependency.

- With nine additional passes across nine families in 180 attempts, the recursive lane accepted the first gain, rejected damage, then accepted a dependent gain from the first parent. The fixed-base lane retained its original base and selected only the first gain. Both transfer and inheritance were detected on scripted research work. Replication remained false.
- Nine additional passes on three families failed the paired gate. The clone, harmful change, protected loss and extra-cost cases produced no finalist. A validation loss retained the initial build after successful development. Removing the research gain withheld both claims. The CLI route was separately refused by the production gate.
- The control exposed an arithmetic fault. The old calculation divided 9 by 60 and then by 3, yielding 0.049999999999999996. The comparison at [controller.py line 754](../rrsi/controller.py#L754) requires `primary["delta"] >= study["config"]["useful"]`. [rule.py line 138](../paired/rule.py#L138) now uses `delta=sum(changes) / (k * len(changes)),`. With 8, 9 and 10 extra passes the primary decisions changed from false, false, true to false, true, true. No tolerance or lower bar was added. This affects a two-policy research claim, not the rejection of the first generated edit.

## Next decision

The strongest immediate control is a candidate and both unchanged copies starting from the same saved state just before an actionable finding. Record corrective operations, verified deliveries, lost successes, refusal receipts, raw spend and accuracy of the answer. A public example alone cannot distinguish the ResponseArgs failures. Estimate how much disagreement remains with matched starting states before sizing a new panel. If controls still diverge, the proposed matching mechanism has failed its purpose. Preserve a separate check on complete fresh repairs, including cases where the intervention never activates.

Reopen inheritance only with an independently replicated sensitivity and risk result for the whole search, compatible prospective pricing, current native controls, qualified graders, disjoint work and approved resources. The historical null-cap mismatch and the difference between functional and verified scoring in live V2 remain open. A new scoring version requires refreshed evidence. The installed sequence 1 is unchanged.

## Reproduction

From the frozen evaluator directory, use a fresh output name. The first command below rechecks reported opportunities. The second replays the pinned archives, executes the supplemental checks and runs all scripted and conditional comparisons. Keep submissions and raw evidence on the evaluator.

```sh
cd /home/evaluator/runs/positive.oaAnnxvt/published
plan=../../luna-branches.b8kk4xPS/inputs.json
inventory=../../luna-cli2.9feElPeC/inventory
python3 paired_opportunities.py "$plan" "$inventory" ../new-opportunities.json
python3 run_eval.py rrsi positive-controls "$plan" "$inventory" ../new-result.json
cmp ../new-result.json ../checked.json
```

The [archived report](2026-12-17-positive-controls.json) has SHA-256 1b7b0d8f55775904753a5c7f7001d5f94748991d4a1180d63cd6aeddd4c59278. The initial result.json used a single final look. The published checked.json restores the original planned second look. This changes the verified signal label from inconclusive to continue. Both replayed the same p-value, costs, vetoes, simulated counts and scripted decisions. The original functional result is unchanged.

The PC passed 462 evaluator tests, 399 Rust tests and the dependency check. Both Clippy runs finished with warnings. The operator confirmed production sequence 1 with no pending recovery. The Mac checkout lacks the five Claude hooks reported by TreeJev doctor. No hooks or plugin changes were needed to execute this evaluator.

## Implementation record

- [paired/rule.py](../paired/rule.py), screen and assess, use one division to compare and report a paired difference.
- [rrsi/control_archive.py](../rrsi/control_archive.py), audit, checks both pinned inventories and records every lost functional pass. It reuses the existing archive and delivery checks.
- [rrsi/positive_controls.py](../rrsi/positive_controls.py), replay and simulate, measure fixed gains on unchanged rows and report cost separately. The implementation reuses the paired statistic and Wilson intervals.
- [rrsi/control_paths.py](../rrsi/control_paths.py), Scripted and path, supply eight controlled cases to the existing evolution and research controller. The production check rejects the experimental CLI route.
- [rrsi/__main__.py](../rrsi/__main__.py), operate, adds positive-controls and the paired resolution field on plan. The prior study design with twelve decisions needs at least eight extra passes over eight families per block even in the best case. The field cannot remove a hold.
- [tests/test_positive_controls.py](../tests/test_positive_controls.py) covers the arithmetic boundary, scheduled looks, suppressed decisions, missing evidence and cost or protection failures.
- [guide/positive-controls.md](../guide/positive-controls.md) records the prospective design and subsequent compatibility and arithmetic checks. [guide/rrsi.md](../guide/rrsi.md) explains the commands.
- [guide/decisions.md](../guide/decisions.md) and [evaluation_decisions.json](../evaluation_decisions.json) record the hold and evidence needed to reconsider it.
