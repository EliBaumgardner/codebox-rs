# Broad delivery acceptance after the failed 48-family screen

**Superseded for planning by [the paired evidence audit](2026-12-19-precision.md).** The alternative below changed both the decision and the evidence budget. Its counts do not establish an improvement over the existing evaluator or a required CodeBox workload.

December 19, 2026. Decision `area-confirmation-20261219`. [Operating guide](../guide/acceptance.md). **The new decision passed both statistical targets under the frozen simulation. The real panel cannot fund or supply it.** The 48 exposed families remain usable for controls and diagnosis. No new inference, pilot, parent change or production deployment occurred.

## What changed the decision

[Decision 91](2026-12-19-objectives.md) tested one fixed screen and ended with a development hold. The correction was to continue improving that screen while preserving the live hold. This experiment separated three possible failures.

- **Too little information.** In the earlier model, the unchanged pass probability is 34/48 and the disagreement probability is 45/135. For the known null and five-point alternative, enumerate every 48-family table of wins, losses, joint passes and joint failures. Sort by the alternative-to-null likelihood ratio and randomize at the boundary of a single 0.05 test. The [Neyman-Pearson upper bound](https://online.stat.psu.edu/stat415/lesson/26/26.1) is **20.10% power** for this binary model. That idealized test knows both distributions, has no regression veto and uses all the error allowance. No retuning of the old threshold can get to 80% in that setting. This is not a bound on experiments using other information or on real model behavior.
- **Aggregate gains covering damage.** A broad promise has to hold in each area. Like [co-primary binary endpoints](https://pmc.ncbi.nlm.nih.gov/articles/PMC4497828/), every area must pass. The exact conditional test uses discordant families. The previous rule could tolerate a noisy loss in an area. A fixed count of losses has a different meaning at different sample sizes. Each area now needs its own evidence of gain. This stronger condition trades power on localized changes for protection under a broad claim. Targeted changes retain separate objectives.
- **Repeated opportunities.** Following [online familywise error control](https://journals.sagepub.com/eprint/AYRRKZX7XMTVHKCFYBJY/full), split the error budget across the two candidate lanes, reserve half for the designated first opportunity, and split the remainder across later rounds. The first broad opportunity receives 0.0125. There is no early acceptance. A failed control or impossible area stops the comparison. Both the simulation and receipt path call the same decision function. A statistical result and a live authorization are separate fields.

## Frozen comparison

The [design](2026-12-19-acceptance/design.json) and [development run](2026-12-19-acceptance/dev.json) compare 8, 512, 2,048, 4,096 and 5,120 confirmation families per area. These are model assumptions. At 2,048 the higher-noise arm detected 306/1,024 first opportunities. At 4,096 it detected 917/1,024, with a simultaneous lower limit above 86%. The first sampled allocation clearing both thresholds advanced to development stress. This does not establish the mathematical minimum.

Two fresh ranges of 10,000 starts per combination covered 16 scenarios and 3, 10, 25, 50 and 100 rounds. The [independent results](2026-12-19-acceptance/qualification.json) contain all 160 cells. Each of 1,600,000 searches includes both candidate lanes and the unchanged comparison. Each cell is assessed separately. Bounds invert the binomial tails, with 0.05 divided over both directions and all cells.

| Test | Worst observed cell | Simultaneous bound | Required |
|---|---:|---:|---:|
| Detection of first five-point gain, 1/3 disagreement | 9,874/10,000 | 98.29% lower | At least 80% |
| Detection of first five-point gain, 1/2 disagreement | 9,057/10,000 | 89.47% lower | At least 80% |
| Any unsafe nomination in either lane | 71/10,000 | 1.065% upper | At most 5% |
| Hidden loss, cumulative loss, null and drift | 0/10,000 in each cell | 0.088% upper | At most 5% |

The maximum risk came from an intermittent protected failure at 100 rounds. In that scenario each protected check independently detects the fault with probability 0.10. The rule sees only observed checks. Intermittent faults with lower visibility can be missed more often. The common drift case changes both arms together. An unobserved provider change affecting just one arm invalidates pairing and is outside this model.

In the three-round mixed scenario, recursive versus fixed-base simulated transfer was 76.38% versus 75.52% in one range and 76.38% versus 75.49% in the other. Unchanged extra attempts averaged about 70.83%. Only 1,561 and 1,568 searches had two or more recursive nominations. The difference is below the earlier five-point useful-effect setting. No superiority claim follows. The sampled shifts assume proposals remain available, with additive effects clipped at the attainable pass rate. That assumption drives near saturation in long searches. This experiment does not test a live model learning from feedback or prove real transfer.

## Price and comparison with the old rule

The [matched audit](2026-12-19-acceptance/cost.json) supplies identical confirmation outcomes to the old and new rules. With 4,096 confirmation families per area the old screen accepted 10,000/10,000 broad gains, the new one 9,903. On a two-point hidden area decline offset by gains elsewhere, the old rule accepted 152/10,000 and the new one zero. Both caught all five-point hidden losses at this size. The bulk of the sensitivity gain over decision 91 came from more information. The new rule's contribution is stronger protection, error allocation and earlier negative decisions. It does not create information on the old bank.

On matched draws, checking the weakest area first and stopping on a failed area reduced mean families examined by 77.76% for no change, 76.73% for hidden five-point harm and 70.74% for cumulative harm. For a broad gain the reduction was 0.11%. These figures count families, not measured provider tokens. The full scripted controller read 25,440 families. The shortened replay stopped after 4,720 on an area loss and one on an immediate protected violation, with the same decisions. All previously paid work stays charged.

The [real preflight](2026-12-19-acceptance/supply.json) read the frozen 48-task Luna plan. Each of the six areas has eight exposed families. The design requires 768 screening families, 96 protected controls and 24,576 independent confirmation families per candidate. At three arms and the original 200,000-token cap the worst-case solver reservation is **15.264 billion tokens per candidate** before overhead. It is not a forecast or a spending request. Actual provider reservation is zero. The signal simulation uses synthetic cost units, an equal per-lane ceiling and variable spend. The retry control matches the recursive assignment count. It cannot establish an affordable live policy, the benefit of retrieval, or a budget-matched advantage for recursion.

## Real integration

The [route results](2026-12-19-acceptance/routes.jsonl) record 48/48 checks on development binary `3b134375`. Each route read a real file, requested a missing file, attempted a prohibited write, performed a permitted write, supplied malformed read arguments and tried a path alias under read-only permissions. The controller compared the observed result with the trace and a separate Linux file-event observer. The stand-ins used the local coder HTTP format, Anthropic, Gemini, Claude CLI with native tools, Codex CLI with the Luna model ID, Gemini CLI, Antigravity CLI and file bridge. No provider sign-in, native OpenAI endpoint or live model billing was exercised.

The staged Mac operator `cedb5323` and isolated evaluator matched over 130 files. The installed operator `1f5c388d` and the staged controller returned the same decision 89 hold, 214,875 continuation tokens and 1,551,624 historical total. The disposable rollback pointer reproduced the installed decision. The evaluator reproduced the complete cost audit byte for byte. The desktop `ad75a900`, signed reference and live parent remain separate. Retain the production hold until disjoint work, applicable operational cost and current route qualification exist. Reopen efficiency work if cheaper evidence satisfies the same tests under independent replication.

## Implementation record

The starting point was the uncommitted decision 91 working copy at `f0ff7f2`. The implementation reused the existing RRSI areas, observer, completion checks, controller, operator relay and version fingerprints. The prior winner, parent-policy and simulation code had no all-area fixed-look confirmation with a distinct preflight for this design.

- `rrsi/acceptance.py`, `critical`, `screen`, `decide` and `audited_panel` share the verified-family decision between observations and simulation.
- `rrsi/acceptance_study.py`, `develop` and `qualify` separate design selection from independent tests, with simultaneous bounds and no permission to dispatch.
- `rrsi/acceptance_runner.py`, `validated`, `prepare` and `replay` reject drift, short supply, repeated lineages and missing charges, and stop when the best remaining outcomes cannot pass.
- `rrsi/acceptance_audit.py`, `power_ceiling`, `saving` and `exercise` compare the old rule and full and shortened decisions.
- `rrsi/route_checks.py`, `check` and `DiskWitness` exercise the built harness against local doubles and watch for transient writes.
- `rrsi/controller.py`, `confirm_delivery` reads a locked panel without changing a parent.
- `rrsi/qualification.py`, `version` and `acceptance_study` bind policy and simulation sources and orchestrate the three study commands.
- `rrsi/__main__.py`, `operate` exposes study and confirmation operations. `pyproject.toml` pins the optional numerical dependencies.
- `tests/test_acceptance.py` checks error allocation, exact small-sample arithmetic, reservation, early holds, area harm, price, drift, repeated evidence, the disk observer and permission controls.
- `guide/acceptance.md` describes the procedure. The guide index, objective guide, decision log, result record and project state identify the evidence and remaining limits.

The final PC suite passed 660 Python tests. Ruff passed for changed Python files. No Rust sources changed during this work. The workspace tests, Clippy and boundary checks from the same Rust working copy remain valid. The seven pre-existing Rust formatting differences recorded in [decision 91](2026-12-19-objectives.md) remain.
