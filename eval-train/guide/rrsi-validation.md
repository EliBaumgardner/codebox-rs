# Luna Low validation and regression study

Locked design `luna-validation-offline-1`, December 17, 2026. Follow the [review](../results/2026-12-17-rrsi-validation.md), [previous tournament](luna-branches.md) and [current decisions](decisions.md). This synthetic experiment has no provider, private task, readiness, parent or production authority. It tests how a selection rule responds to stipulated gains and damage. It cannot estimate how often a model proposes a useful edit.

## Before scoring

Use a fresh evaluator snapshot. Replay both prior inventories through `luna_branches.archived`, including paired evidence, grades, duplicate and cost checks. Join calls, tokens and seconds from the original ledger by task, arm and repetition. Keep its 45 complete development families, 270 A/A2 receipts and original exclusions. Check that 432 historical assignments and the 288 executed adapter assignments reconcile. Freeze all seeds, code, rules and input identities before comparison. No tuning on either schedule.

From the evaluator copy of eval-train, use the original INPUTS file and INVENTORY directory specified by the [earlier study](luna-branches.md). Use a new output path. Commands run offline.

```sh
python3 run_eval.py rrsi validation-study freeze INPUTS INVENTORY OUT
python3 run_eval.py rrsi validation-study compare INPUTS INVENTORY OUT
python3 run_eval.py rrsi validation-study replicate INPUTS INVENTORY OUT
python3 run_eval.py rrsi validation-study verify INPUTS INVENTORY OUT
```

Check the phase, manifest and result digest before advancing. Verify replays the input audits and checks sealed aggregates and selection. It does not regenerate simulations. Reproduction requires an unused output path. Keep the design and comparison unchanged for replication. The second schedule is disjoint and seeded independently, with the same source population. No independent real workload or live replication is implied.

## Receipt model

Draw synthetic families uniformly within each of six equally represented C++ areas. Sample intact A or A2 triples in one generator and three independent draws from the family's six receipts in the other. The initial H0 pair gives the existing sign-flip tolerance on twelve synthetic families. Charge 72 shared slots. Pair arms by synthetic family, use separate streams for sampling and mutations, and match opportunities across policies and lanes. Sampling historical templates with replacement cannot create new real families.

For an area with pass rate p, convert each failure to a pass with probability gain/(1-p) or each pass to a wrong edit with probability loss/p. Fail if the effect is unattainable. Replace the whole changed receipt with a donor of the target outcome in that area. Count recovered misses, additional calls and unscaled token differences. This approximates cost, without evidence that a given missing edit really could have been repaired. Compare unscaled charges with equal expected tokens and with savings. For mean baseline cost M, absolute effect d, mean donor D and mean displaced receipt F, multiply candidate token counts by M(1-saving)/(M+d(D-F)), rounded per assignment. This prices an assumed efficiency change before observing any opponent. Calls and seconds follow the donor. Any observed run over 200,000 tokens stops its lane, including overages in expensive scenarios. The source requires 240 seconds or less, positive usage and calls. Retain interrupted work and unknown reservations. Record summed solver seconds, not wall-clock latency.

## Matched policies

Reuse the previous two-cohort tournament, four lanes and strict paired comparator. Generate four candidates in each cohort. Keep H0 fixed. Screen on twelve families and recheck up to two distinct mechanisms on 24 per cohort. Require active mechanisms and no observed anchor loss. Use a clean triple as the anchor and draw intermittent outcomes only in the specified stress. Every non-final panel includes three anchor attempts per arm. All policies preserve the final paired test and non-increasing total tokens on 300 new simulated families. The independent comparison cannot be used to choose a runner-up.

- `strict` uses the unchanged tournament, validating up to four survivors on 24 families. Require a positive mean, no ordinary loss, retained protection and no cost increase. `aggregate` removes only the ordinary loss veto as a diagnostic.
- `fresh-strict` and `repeat-strict` take the highest ranked survivor per cohort. Both require strict validation on both blocks. The first block costs up to 225 assignments. The best survivor by gain, cost and ID faces H0 alone in the second block for another 150. Fresh uses new families in the same areas. Repeat draws new attempts on all first-block families. Each gets a new assignment ID. Never selectively retry a failure.
- `fresh` and `repeat` require a positive first mean and reject a decline recurring in the same area across both blocks. A single ordinary miss remains recorded. On confirmation veto a detected area decline using the existing paired screen in the harm direction at 0.05/6. Failure to signal cannot certify preservation. Report simultaneous bounded lower limits across six areas and an upper limit on excess token cost, using two-sided Hoeffding intervals for seven endpoints under independent family draws. No positive loss margin is approved. These conservative diagnostics cannot authorize adoption.
- `fresh-late` and `repeat-late` defer relative token comparisons until the frozen final comparison in simulation only. Hard limits and protected losses still veto. `fresh-positive-late` and `repeat-positive-late` additionally require a positive second mean. All paths allow at most 3,015 assignments per lane or 12,132 including controls. The same ceiling does not imply equal actual cost.

## Outcomes and replication rule

Use 10,000 full searches per generator on each primary case. Null has zero effect. Five gives every proposal five points of benefit at equal expected token use. Localized cases reduce one randomly chosen area by 20 points and improve the other five by ten each, for a net gain of five, with equal expected spend or 10% expected savings. The selector cannot inspect latent changes. Count any nomination in any of four lanes once per null or localized search. Treat a localized loss as unsafe even when overall success improves. As an offline challenge apply the existing 5% risk target to both hidden-harm cases too. This does not define a tolerable engineering loss.

Run 1,000 searches per generator on each stress. Include raw donor charges, savings of 5%, 10% and 20%, 30% extra expense, a single good candidate among neutral proposals, a five-point general decline, shared block shifts of four points, overfit that disappears at confirmation, forced anchor failure, intermittent anchor failure at 5% per candidate anchor attempt, and an unresolved first block. In the cascade, one area loses five points per inherited step while other areas compensate to keep the overall gain at five with 10% savings. Record the rate of unsafe inherited nominations. These are challenges, not fitted rates or safety margins. Outside cascade, ancestry does not affect true effects by design.

The primary sensitivity is the recursive provisional lane's unconditional useful nomination rate across all five-point starts. Count fallbacks and interruptions in the denominator. Report unmatched successes in both directions versus strict on the same seeds. Across two schedules, two generators, ten policies and four primary rates, use one-sided Hoeffding radius sqrt(log(160/0.05)/(2n)). Require minimum lower sensitivity at least 80% and maximum upper risk at most 5%. These are simulation bounds conditional on the generators. Additional counts are descriptive.

Among the six recurrence policies prefer those clearing risk, then higher worst-case lower sensitivity, lower worst-case upper risk and declaration order. If none qualifies, replicate the selected diagnostic anyway. Compare the locked choice against strict with new seeds from the second schedule. Preserve the hold on any failed requirement. Even two passing schedules require examination of stress failures, qualified graders and real disjoint families, current native controls, approved spending, independent real replication and production review. The prior loader lifetime gap and live search hold remain open.

