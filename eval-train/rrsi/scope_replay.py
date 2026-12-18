"""Conditional, offline review of focused changes on the pinned unchanged copies."""

from collections import Counter
from math import ceil
from random import Random

from paired import rule
from . import selection, stability

SEEDS = (171221, 171222)
FOLLOW_UP = (171223, 171224)
STARTS = 10000
TARGETS = 3
SAVING = 0.10
ALPHA = 0.05
COMPARISONS = 12
CASES = ("unchanged", "focused", "misplaced", "damage", "saving")


def block(pairs, case, prices, partial):
    count = len(pairs)
    attempts = 3 * count
    old = sum(a[1] for a, b in pairs)
    new = sum(b[1] for a, b in pairs)
    if prices == "equal":
        new = old
    if case == "saving":
        new = new * 9 // 10
    delta = [b[0] - a[0] for a, b in pairs]
    rescued = 0
    missed = sum(b[3] - a[3] for a, b in pairs)
    if case in ("focused", "misplaced", "damage"):
        offset = 0
        if case == "misplaced":
            offset = TARGETS
        for i in range(offset, offset + TARGETS):
            if not pairs[i][1][2]:
                if partial:
                    continue
                return None
            rescued += 1
            delta[i] += 1
            if pairs[i][1][3] == 3 - pairs[i][1][0]:
                missed -= 1
    if case == "damage":
        remaining = ceil(0.07 * 3 * (count - TARGETS))
        for i in range(TARGETS, count):
            drop = min(remaining, pairs[i][1][0])
            delta[i] -= drop
            remaining -= drop
        if remaining:
            return None
    target = sum(delta[:TARGETS])
    panel = stability.Panel(
        target,
        sum(delta) - target,
        attempts,
        old,
        new,
        delivery_loss=partial and missed > 0,
        parent_passes=sum(a[0] for a, _ in pairs),
    )
    return panel, delta, rescued


def compare(panels, tolerance):
    if None in panels:
        return ("infeasible",)
    (first, common, n), (fresh, changes, m) = panels
    signal = rule.screen(changes, 3, ALPHA, True, proposals=COMPARISONS)
    common_gain = sum(common) / first.attempts
    gain = sum(changes) / fresh.attempts
    results = ["feasible", f"rescued_{n + m}"]
    early = (
        first.child_tokens <= first.parent_tokens
        and fresh.child_tokens <= fresh.parent_tokens
    )
    if early and common_gain >= 0 and signal == "gain":
        results.append("paired")
    if (
        early
        and common_gain >= 0
        and signal == "inconclusive"
        and abs(gain) <= tolerance
    ):
        results.append("explore")
    verdict = stability.review(first, fresh, tolerance, SAVING)
    common_holds = []
    if common_gain < 0:
        common_holds.append("development decline against parent")
    if first.child_tokens > first.parent_tokens:
        common_holds.append("cost against parent")
    price = []
    if fresh.child_tokens > fresh.parent_tokens:
        price.append("increased tokens")
    state = dict(parent="H0", high=0, accepted=[])
    screening = dict(
        holds=common_holds, branch_holds=[], scores=dict(child=common_gain)
    )
    paired = dict(
        signal=signal, holds=price, nominate=signal == "gain", stability=verdict
    )
    result = selection.advance(state, "child", screening, paired, can_extend=True)
    if result["accepted"]:
        results.append("confirmed_screen")
    if result["provisional"]:
        if early:
            results.append("provisional")
        results.append("pooled_provisional")
    return results


def run(audit, pool):
    rows = []
    for row in audit["copies"]["rows"]:
        arm = {"A": "baseline", "A2": "control"}[row["arm"]]
        rows.append(dict(row, arm=arm))
    tasks = [t for t in audit["tasks"] if t["id"] in {r["task"] for r in rows}]
    tolerance = selection.noise(rows, tasks, 3, ALPHA)
    missed = Counter((r["task"], r["arm"]) for r in rows if r["incomplete"])
    names = sorted({r["task"] for r in rows})
    records = [
        [(*v, missed[name, arm]) for v, arm in zip(pair, ("A", "A2"), strict=True)]
        for name, pair in zip(names, pool, strict=True)
    ]
    output = {}
    for seed in SEEDS + FOLLOW_UP:
        rng = Random(seed)
        totals = {
            f"{case}/{price}": Counter()
            for case in CASES
            for price in ("equal", "observed")
        }
        for _ in range(STARTS):
            data = [pair[:: rng.choice((-1, 1))] for pair in records]
            rng.shuffle(data)
            split = len(data) // 2
            for key, counts in totals.items():
                case, price = key.split("/")
                parts = [
                    block(part, case, price, seed in FOLLOW_UP)
                    for part in (data[:split], data[split:])
                ]
                counts.update(compare(parts, tolerance))
        output[str(seed)] = totals
    return dict(
        tolerance=tolerance,
        starts=STARTS,
        targets=TARGETS,
        decisions=COMPARISONS,
        saving=SAVING,
        counts=output,
        scope="Archived conditional screen, no independent root or live qualification",
    )
