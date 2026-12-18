"""Matched development screening. Production calibration remains independent."""

from collections import Counter
from functools import lru_cache
from math import comb
from random import Random

from simulate_evaluation import detects

# Finite prespecified looks. Error budget per direction per experiment.
STANDARD = ((3, 0.01), (6, 0.04))
PRECISE = ((6, 0.005), (12, 0.005), (30, 0.04))
PLANNING_GAIN = 0.02


def validate(looks):
    if (
        not looks
        or any(type(k) is not int or k < 1 or not 0 < a <= 0.05 for k, a in looks)
        or any(x[0] >= y[0] for x, y in zip(looks, looks[1:]))
        or sum(a for _, a in looks) > 0.05 + 1e-12
    ):
        raise ValueError("invalid information times or alpha spending")


@lru_cache(maxsize=4096)
def distribution(sizes):
    """Under the sharp null, exchange the entire pair of repeat vectors per family."""
    mass = Counter({0: 1})
    for size, n in sizes:
        block = [(size * (2 * k - n), comb(n, k)) for k in range(n + 1)]
        next_mass = Counter()
        for value, count in mass.items():
            for shift, m in block:
                next_mass[value + shift] += m * count
        mass = next_mass
    return tuple(sorted(mass.items()))


def tail(deltas):
    observed = sum(deltas)
    mass = distribution(tuple(sorted(Counter(abs(d) for d in deltas if d).items())))
    return sum(n for x, n in mass if x >= observed) / sum(n for x, n in mass)


def screen(deltas, k, alpha, final, *, proposals=1):
    """No opportunistic peeking. Continue only positive, unresolved comparisons."""
    if (
        not deltas
        or any(type(d) is not int or abs(d) > k for d in deltas)
        or type(proposals) is not int
        or proposals < 1
        or not 0 < alpha <= 0.05
        or k < 1
    ):
        raise ValueError("invalid comparison")
    limit = alpha / proposals
    if detects(deltas, limit):
        if sum(deltas) / (k * len(deltas)) >= PLANNING_GAIN:
            return "gain"
        return "below_planning_gain" if final else "continue"
    if detects([-x for x in deltas], limit):
        return "harm"
    if final:
        return "inconclusive"
    if sum(deltas) <= 0:
        return "futility"
    return "continue"


def assess(tasks, rows, looks=STANDARD, *, proposals=1, seed=20261216):
    validate(looks)
    task_ids = {t["id"] for t in tasks}
    if not tasks or len(task_ids) != len(tasks) or len({t["family"] for t in tasks}) != len(tasks):
        raise ValueError("one task per independent family required")
    negative = dict(action="stop", signal="invalid", nominate=False, production_ready=False)
    if not rows or len(rows) % (2 * len(tasks)):
        return dict(negative, reason="incomplete block")
    k = len(rows) // (2 * len(tasks))
    if k not in dict(looks):
        raise ValueError("not a planned look")
    slots = {(r["task"], r["block"], r["arm"]): r for r in rows}
    if set(slots) != {(t, b, a) for t in task_ids for b in range(k) for a in ("old", "new")}:
        return dict(negative, reason="invalid slots")
    if any(r["status"] == "violation" or r.get("hard_failure") for r in rows):
        return dict(negative, signal="veto", reason="hard violation")
    if any(
        r["status"] not in ("pass", "fail", "missing_edit")
        or type(r.get("tokens")) is not int
        or r["tokens"] <= 0
        or r["passed"] is not (r["status"] == "pass")
        for r in rows
    ):
        return dict(negative, reason="unresolved grade or usage")
    names = sorted(task_ids)

    def diffs(depth):
        return [
            sum(slots[t, b, "new"]["passed"] - slots[t, b, "old"]["passed"] for b in range(depth))
            for t in names
        ]

    for d, alpha in looks:
        if d >= k:
            break
        if screen(diffs(d), d, alpha, False, proposals=proposals) != "continue":
            raise ValueError("sampling after terminal look")
    changes = diffs(k)
    alpha = dict(looks)[k]
    signal = screen(changes, k, alpha, k == looks[-1][0], proposals=proposals)
    losses = [t for t, c in zip(names, changes) if c < 0]
    protected = {t["id"] for t in tasks if t.get("protected")}
    spend = {a: sum(r["tokens"] for r in rows if r["arm"] == a) for a in ("old", "new")}
    holds = []
    if spend["new"] > spend["old"]:
        holds.append("increased tokens")
    if protected.intersection(losses):
        holds.append("protected decline needs independent review")
    if any(r.get("over_reference") for r in rows):
        holds.append("over reference budget")
    rng = Random(seed)
    areas = {}
    for t, v in zip(names, changes):
        area = next(q["area"] for q in tasks if q["id"] == t)
        areas.setdefault(area, []).append(v)
    # Descriptive only. Adaptive decisions use exact tests, never this interval.
    draws = sorted(
        sum(sum(rng.choices(a, k=len(a))) for a in areas.values()) / (len(names) * k)
        for _ in range(10000)
    )
    return dict(
        action="continue" if signal == "continue" else "stop",
        signal=signal,
        nominate=signal == "gain" and not holds,
        production_ready=False,
        repeats=k,
        alpha=alpha / proposals,
        delta=sum(changes) / (k * len(changes)),
        p_gain=tail(changes),
        p_harm=tail([-v for v in changes]),
        descriptive95=[draws[249], draws[9749]],
        holds=holds,
        losses=losses,
        gains=[t for t, c in zip(names, changes) if c > 0],
        unchanged=sum(x == 0 for x in changes),
        tokens=spend,
        observed_passes={a: sum(r["passed"] for r in rows if r["arm"] == a) for a in spend},
    )
