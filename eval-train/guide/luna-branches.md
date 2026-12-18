# Luna Low provisional branches

December 17, 2026. Development study `luna-branches-development-1`. Keep [version 2](rrsi.md) intact. The [entry decision](decisions.md) still holds live search. The new [tournament](../rrsi/branches.py) has no live search command, provider credentials or installer. Production remains on sequence 1.

## Decision and design

Can an inconclusive edit produce a useful descendant without replacing H0? Compare provisional selection and a strict paired comparator, each with a recursive and a fixed-H0 lane under the same opportunity and solver ceiling. This is a new two-cohort design. The version 2 three-round estimates remain a separate experiment.

The [RRSI method](https://arxiv.org/html/2609.24972v3) and [released trajectory](https://regularized-rsi.com/data/evolution.js) motivate an experiment on temporarily retaining uncertain edits. A score decline in that trajectory cannot establish a causal benefit. [Adaptive data analysis](https://arxiv.org/abs/1506.02629) motivates locking the finalist before independent work. We borrow staged resource allocation from [successive halving](https://arxiv.org/abs/1502.07943). We retain spend and protection holds.

1. Use the verified historical Luna Low CLI plan and inventory. Exclude all three disputed families together. For each simulated search draw a matched unchanged pair on twelve families. Use its attainable family sign-flip tolerance. Do not import the historical 0.096 or use the 100-round stress as a gate.
2. Freeze four proposals before each of two cohorts. Test H0 and proposals on 12 simulated families and a stable protected anchor. Recheck at most two distinct mechanisms and H0 on 24 new family draws and the anchor. Require known charges, no higher total cost, no protected loss and an active mechanism. A provisional edit within the H0 noise band gets at most one descendant in the second cohort. All other bases remain H0. The stricter comparator requires no aggregate decline plus a paired signal at recheck using 0.05 divided over 16 potential decisions. Both paths keep the trusted parent fixed.
3. Use a separate 24-family validation block and the anchor. Require improved aggregate performance, no individual loss and no higher total cost. Choose the highest score, breaking ties by cost then ID. Fall back to H0 when nothing qualifies. Lock one winner before scoring 300 new simulated family draws against H0 with one fixed paired test at 0.05 and a cost hold. This is a single optimizer contrast. It gives no independent statistical claim about differences among the four optimizers.
4. The basic 2,592 solver illustration omitted explicit validation and anchor work. Budget another 48 anchor assignments during screening and 375 assignments for validation, for at most 3,015 per lane plus 72 shared unchanged draws. Reserve 12,132 solver assignments across the four lanes at full capacity before proposals, builds, audits, ablations or replication. No funds are assigned for a live comparison.

The [generator](../rrsi/luna_branches.py) samples complete triples or individual joint receipts independently by arm conditional on a family. New synthetic indices are sampled with replacement from 45 historical families. They cannot supply fresh real families. A pass change is applied to the outcome with its original cost and time. Equal expected spend and forced equal realized spend are different scenarios. Only the five-point variable-spend case and the null are the decision targets. Use 10,000 seeds per generator for each core scenario and 1,000 for each stress. The target is at least 80% lower-bound detection of a sustained five-point improvement by the recursive branch lane and at most 5% upper-bound chance of any false nomination across four lanes under the null. Use simultaneous one-sided Hoeffding bounds over four endpoints. Report synthetic interruptions separately. No simulated result can authorize a proposal.

Run on a new isolated evaluator copy with an unused output directory.

```sh
python3 run_eval.py rrsi luna-branches INPUTS INVENTORY OUT
python3 rrsi_branch_audit.py INPUTS INVENTORY OUT ATTRITION
```

INPUTS supplies the frozen paths from the version 2 pilot protocol. INVENTORY is the original Luna CLI inventory including its cli-plan.json and raw receipts. The second command checks attrition on exactly the same seeds. Do not give score feedback to a new proposer or change a rule after opening results.

## Separate native measurement

The changed command-line client and Rust sources invalidate exact native cost evidence. The [unchanged diagnostic](../luna_unchanged_block.py) asks only whether four copies of today's binary on one exposed repair produce identical spend and verdicts and whether every receipt can be regraded. FrameClock was selected because its stateful callback failed independent checks despite a public pass. The original measurements span both successes and failures. This is a diagnostic of the cost assumption in the simulation. It cannot estimate power, certify a root, promote a candidate or start search.

Before dispatch require matched build hashes, pinned worker and host identities, original starter, reference, alternative and incomplete controls, and new scripted valid, malformed, missing and duplicate-read checks. Use GPT-6 Luna Low through the authenticated Mac CLI, native duplicate-read references and the independent evaluator. Freeze the protocol first. Four identical slots, seed 61419003, one pass each in randomized order. No retries. Limits are 240 seconds and 200,000 reported tokens per slot and 24 total CLI calls. A call can overshoot before reporting usage. On any uncertainty preserve the reservation and halt. Only the complete block may be replayed. Do not treat this exposed task as an independent check for any later claim.

