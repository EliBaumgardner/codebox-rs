# What survived the Luna validation study

December 17, 2026. **Retain H0. No policy met the entry standard.** The strongest diagnostic repeated the whole validation block and deferred relative token comparisons until independent confirmation. It recovered many simulated gains. Small accumulating losses and occasional protected failures frequently escaped detection. A favorable average could conceal either. No live search, parent change or release was made.

[Locked protocol](../guide/rrsi-validation.md) and [aggregate records](2026-12-17-luna-validation.json). This implements the [validation review](2026-12-17-rrsi-validation.md) in the offline tournament. The solver evidence comes from existing Luna Low development runs. The improvements and damage were generated. No new model calls, live proposals or private C++ families were used.

## Comparison

Each cell counts searches with the nominated outcome out of 10,000, using intact triples then individual receipt draws. Benefit counts the recursive provisional lane. Risk counts any nomination across all four matched lanes. The large hidden loss is a 20-point decline in one area offset by ten-point improvements in each of the other five. The net gain is five points. The last column also assumes 10% expected token savings.

| Validation rule | Useful five-point gain | No actual change | Hidden loss | Hidden loss with savings |
|---|---:|---:|---:|---:|
| Current strict control | 140 / 21 | 0 / 0 | 33 / 13 | 338 / 82 |
| Aggregate alone | 1,725 / 1,438 | 8 / 15 | 1,536 / 1,271 | 8,794 / 7,568 |
| Strict on both fresh blocks | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| Strict on the repeated block | 7 / 0 | 0 / 0 | 0 / 0 | 2 / 0 |
| Fresh with area review | 579 / 442 | 2 / 2 | 7 / 12 | 108 / 170 |
| Repeat with area review | 557 / 440 | 1 / 1 | 4 / 20 | 117 / 165 |
| Fresh with deferred cost | 3,714 / 2,927 | 17 / 34 | 45 / 107 | 113 / 204 |
| Repeat with deferred cost | 3,632 / 2,953 | 26 / 40 | 45 / 99 | 118 / 208 |
| Fresh with deferred cost and a second positive mean | 3,156 / 2,381 | 5 / 20 | 37 / 92 | 99 / 167 |
| Repeat with deferred cost and a second positive mean | 3,102 / 2,414 | 16 / 24 | 40 / 78 | 99 / 182 |

The earlier 114 and 24 nominations came from a different generator, task mix and seeds. The matched benchmark here is 140 and 21. Simply removing the loss veto produced a low null error yet often accepted a damaging change that saved tokens. Include localized harm in future decisions even if the no-change check looks excellent.

The locked ranking chose `repeat-late` by the weaker of the two generators after checking primary risk. The observed edge over `fresh-late` on individual draws was only 26 searches, while fresh won by 82 using triples. There is no established superiority of repeating tasks for generalization. With the existing early cost policy, the two area-review schedules reached only 4.40% to 5.79%. Most of the increase depended on the experimental timing of the token decision.

## How much work it took

In the five-point comparison on identical seeds, `repeat-late` alone nominated 3,536 and 2,942 times. Strict alone nominated 44 and ten times. As a paired difference across all starts that is 34.92 and 29.32 percentage points. The two schedules shared an assignment ceiling. The repeat lane used about 2,587 and 2,427 assignments per search versus 925 and 886. Mean simulated solver tokens rose from 44.28 and 42.49 million to 121.67 and 114.28 million per lane. These include the cost of reaching confirmation more often and exclude shared controls, proposals, builds and ablations. They are simulated totals, not a bill.

The [receipt join](../rrsi/validation_receipts.py#L117-L164) replayed the original records and conditional donor pool. Among the 270 complete A/A2 records, 32 missing edits averaged 15,780 tokens and one call. The 197 passing submissions averaged 50,790 tokens and 2.76 calls. The remaining 41 were wrong. The unscaled donor scenario retains this expense. The neutral scenario assumes offsetting efficiency to keep expected tokens equal, with real variation between draws. Donor replacement is a model of possible costs. It cannot establish that a change would deliver those savings.

## Independent seed replication

A separate evaluator code copy verified the sealed comparison before opening the second schedule. The two phases each used 106,000 different search seeds across 34 generator and scenario combinations. Ten policies in comparison and two in replication each used four matched lanes. Lane results are correlated. Count the search as the unit. Both schedules reused the same empirical source population. Replication tests Monte Carlo stability under the stated assumptions. It cannot demonstrate transfer to new repositories.

| Five-point outcome out of 10,000 new starts | Whole triples | Individual draws |
|---|---:|---:|
| Reached first validation | 10,000 | 10,000 |
| Sent a finalist to the repeat block | 9,221 | 8,900 |
| Lost ground in the same area twice | 1,438 | 2,139 |
| Reached independent confirmation | 7,783 | 6,761 |
| Paired quality signal | 7,594 | 6,074 |
| Quality signal and token parity or savings | 3,698 | 2,934 |
| Nominated after area alarm check | 3,697 | 2,934 |
| Strict control nominations | 137 | 30 |

The worst simultaneous lower bound on useful nominations was 27.52% in comparison and 27.33% in replication, below 80%. The maximum upper bound on any false or unsafe nomination in the three specified risk scenarios was 4.09% and 4.45%, within the proposed 5% limit. These bounds round conservatively. Replication counted 21 and 41 nominations under no change, 37 and 96 for localized harm, and 101 and 244 for localized harm with savings. The zero-margin simultaneous quality bound did not establish preservation in any five-point confirmation. Lack of an alarm cannot certify safety.

**The new limitation is visible before the final cost decision.** Even with that check removed after selection, the two signal counts top out at 75.94% and 60.74% in this replication. Of the signals, 3,896 and 3,140 failed the cost check. Requiring a realized tie or savings when expected costs match discards many gains. In the unscaled delivery scenario only 90 and 122 of 1,000 starts earned nominations. With 5%, 10% and 20% expected savings the counts were 756/593, 751/603 and 764/591 respectively. None reached 80% across both assumptions. No tested savings value solved the full problem.

## Where regression detection still fails

The following are stress diagnostics on 1,000 replication seeds per generator. They are outside the three primary risk scenarios.

- **Occasional protected harm.** A forced visible protected loss allowed zero finalists and invalid receipts held every lane. When each exposed candidate anchor attempt had only a 5% chance of failing, 624 and 475 searches still nominated an unsafe candidate in at least one lane. The workflow correctly vetoes observed failures, yet three independent attempts have a 0.95³ or 85.7% chance of missing a 5% failure in a single block. Rechecking winners on a broad independent protection panel matters. One repeated anchor cannot stand in for it.
- **Accumulation.** A five-point area loss on a first edit became ten points on an inherited edit. Other gains and assumed savings offset the damage. In 582 and 546 searches some unsafe candidate was nominated across the four lanes. In the recursive provisional lane specifically, 59 and 79 nominations were damaging descendants, out of 121 and 124 inherited finalists. These denominators are selected. They are not estimates of the propensity of real changes to cause damage.
- **Scarce useful ideas.** With one beneficial candidate among eight, the selected lane nominated 213 and 113 candidates, including two and one neutral ones. Under overfit that disappeared at confirmation, four and ten searches produced a false nomination in at least one lane. Under a general decline there were zero. Under matched block drift there were four and seven. With 30% extra expected spend, 1,000 and 999 primary lanes hit an overrun. No candidate was nominated.

**Next decision.** Keep the strict policy as the reference and preserve production protections. Before another search, price independent protection against rare failures and smaller cumulative losses. Compare each descendant to the original and historical best on matched capabilities. Require simultaneous evidence of retention on the binding areas. Test a cost-saving intervention against equivalent delivery and accuracy, including token spend per verified repair. Freeze a new protocol and reject a design that cannot support those decisions at its available family count. Keep the [loader lifetime gap](2026-12-17-required-edit.md) open. This study reuses historical grades and cannot resolve that issue.

## Why Luna sometimes left the workspace untouched

The archived CLI did two separate jobs. Luna drafted a structured work order in a read-only process. A guarded worker could then edit the C++ files. In the [original adapter](../luna/cli_host.py#L106-L128), the prompt calls this a “text-only drafting task”, says “Do not use local tools” and permits an empty list for completion or a concrete blocker. `decode_action` at lines 89–103 extracts top-level operations. Without any, it returns the text. A reply could end the attempt even while the file still contained the stub.

I read the final agent message of `cli-0.json` for every CodeBox missing edit in the original 432-slot inventory, including the three families excluded from statistical estimation. **All 34 misses had one call, exit code zero, edit and write in the catalog and an empty top-level operations list.** The ledger labeled 27 answered and seven needsYou. A handoff label says nothing about whether a repair landed.

- Six had a nonempty operations object serialized inside the text. One more, `arrow_defaults.2.A`, began a fenced JSON list. Neither form is authorization. Never execute embedded prose.
- In the remaining replies, some claimed completion before execution. For example, `flag_queue.0.A` claimed the check passed. Others described a blocker, such as the read-only workspace in `analysis_handoff.2.A` or absent execution history in `damage_sweep.0.A2`. The latter is normal before the first action. These are observations of the replies. The receipts cannot identify a single causal phrase.
- In the [four-copy native diagnostic](2026-12-17-luna-branches.md), both passing FrameClock copies supplied three first-step operations. Copy A put a proposed edit inside text. Copy B recognized the broken implementation but interpreted drafting as reviewing completed work. The [native auditor](../rrsi/transport.py#L150-L173) reconstructs the original worker prompt. This small diagnostic demonstrates recurrence, not prevalence on a new build.

The separate [paired adapter study](../guide/paired-result.md) surfaced the actual file state, changed instruction order and allowed one bounded clarification for a valid empty first action. In the frozen evaluator at `luna-paired.bNyMYdB6/luna/cli_study.py:217–229`, that path requires the new arm and the state-aware delivery setting. Nine attempts used it and eight passed. The full revision had 0/144 missing versus 17/144, but 26 wrong submissions and 45.2% more tokens. The study does not isolate the cost or effect of the clarification. The newer required-edit worker for the local model is a separate route.

For a future native change, distinguish “no attempt yet” from a verified completion using actual source changes and check receipts. Require the next authorized operation or a specific evidenced blocker. Test early summary, genuine blockers, malformed and nested actions, reverted edits and an already complete task. Compare independently verified repairs, lost passes, extra calls and spend under matched budgets. This study changes no worker prompt, permission or execution behavior.

## Reproducibility

The evaluator run is `~/runs/luna-validation.vYkQoul2`. The original snapshot ran freeze and compare. A separate matching copy ran replicate. Verification read the archive again, checked both sealed result hashes, confirmed the selected policy and reconciled counts. The public JSON includes the frozen design and both aggregate results. The manifest digest starts with `8e433fb5fde1`, comparison with `2d4964e2e9b3` and replication with `4802311a636e`. Reproduce from the [protocol](../guide/rrsi-validation.md) in an unused output directory. Use the old frozen controller for the earlier branch study.

The implementation reuses [tournament accounting](../rrsi/branches.py#L120), [paired decisions](../paired/rule.py#L47), unchanged variation, receipt audits and immutable JSON writes. [Receipt generation](../rrsi/validation_receipts.py#L165), [review and alarms](../rrsi/validation_policy.py#L51) and [selection and replication](../rrsi/validation_study.py#L102) run offline. No Rig turn mechanic changed. Counts in `results` are sums per scenario. An absent event counter means zero. Divide by `n` for per-search means and by `confirmed` for conditional confirmation diagnostics. The shared root block is recorded separately. The all-lane counters exclude that block. The uniform scenarios supply identical effects irrespective of ancestry, so they provide no evidence that recursion outperforms fixed-base search.


## Checks and implementation record

The active PC passed 397 workspace tests, the boundary check and 341 evaluator tests. The focused tournament and validation suites passed 40 tests. Both required Clippy invocations finished successfully with warnings. The [new tests](../tests/test_rrsi_validation_study.py) exercise missed writes, changed costs, tied losses, repeated decline, inherited damage, vetoes, disjoint schedules, selection, sealed results and tampering. No production binary was rebuilt or installed.

- `rrsi/__main__.py` adds the offline `validation-study` command and its four phases.
- `rrsi/branches.py` lets the synthetic tournament request a second validation block and optionally defer relative cost in experimental ranking. The final cost check remains mandatory.
- `rrsi/validation_receipts.py` joins archived outcomes, calls, costs and time. It generates area-specific effects, cost scenarios and protected failures.
- `rrsi/validation_policy.py` records paired losses even in ties, checks recurring area declines and measures the independent finalist.
- `rrsi/validation_study.py` freezes inputs, compares policies, selects the replication subject and checks matched accounting and result digests.
- `guide/rrsi-validation.md` preserves the protocol. The decision log and evaluation guide record the hold and the evidence needed to reconsider it.
