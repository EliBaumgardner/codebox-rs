"""Decisions are advisory. Only selection.advance changes the confirmed parent."""

from .. import selection


from functools import lru_cache
from math import exp, log
from paired import rule
from promotion.common import fingerprint


def control(rows, tasks, k, alpha, comparisons):
    return selection.compare(rows, "parent", "child", tasks, k, alpha, comparisons)


VERSION = 3
POLICIES = ("paired", "sequential", "bayes", "explore", "hybrid", "stability")


def schedule(policy, n):
    if policy not in POLICIES or n < 1:
        raise ValueError("unknown selector or empty allocation")
    if policy in ("sequential", "hybrid"):
        if n < 2:
            raise ValueError("two disjoint family blocks required")
        return (n // 2 if policy == "sequential" else max(1, n // 4), n)
    return (n,)


# Discrete random-effects logistic model. Integrate out each family's
# shared difficulty and its deviation from the population log odds shift.
GRID = tuple(i / 4 for i in range(-12, 13))


@lru_cache(maxsize=2048)
def likelihood(a, b, k):
    def probability(p, count):
        return p**count * (1 - p) ** (k - count)

    return tuple(
        log(
            sum(
                probability(x / 10, a)
                * probability(1 / (1 + exp(-effect - u) * (10 - x) / x), b)
                * w
                for x in range(1, 10)
                for u, w in ((-0.5, 1), (0, 2), (0.5, 1))
            )
            / 36
        )
        for effect in GRID
    )


def posterior(pairs, k, scale=1.0):
    lp = [-0.5 * (x / scale) ** 2 for x in GRID]
    for a, b in pairs:
        lp = [p + v for p, v in zip(lp, likelihood(a, b, k))]
    peak = max(lp)
    mass = [exp(v - peak) for v in lp]
    return dict(benefit=sum(mass[13:]) / sum(mass), harm=sum(mass[:12]) / sum(mass))


def assess(policy, pairs, k, alpha, comparisons, total, tolerance=0):
    """Shared decision statistic for validated count pairs and offline trials."""
    looks = schedule(policy, total)
    if len(pairs) not in looks:
        raise ValueError("unplanned look")
    final = len(pairs) == total
    delta = [b - a for a, b in pairs]
    gain = sum(delta) / (k * len(delta))
    if policy == "hybrid" and not final:
        post = posterior(pairs, k)
        return ("continue" if post["benefit"] > post["harm"] else "futility"), post
    if policy == "bayes":
        post = posterior(pairs, k)
        prior = posterior(pairs, k, 0.5)
        cutoff = 1 - alpha / comparisons
        if (
            min(post["benefit"], prior["benefit"]) >= cutoff
            and gain >= rule.PLANNING_GAIN
        ):
            signal = "gain"
        elif post["harm"] >= cutoff:
            signal = "harm"
        else:
            signal = "inconclusive"
        return signal, dict(**post, skeptical=prior)
    if policy == "hybrid":
        delta = delta[looks[0] :]
    spend = alpha / len(looks) if policy == "sequential" else alpha
    signal = rule.screen(delta, k, spend, final, proposals=comparisons)
    if policy == "explore" and signal == "inconclusive" and abs(gain) <= tolerance:
        signal = "explore"
    return signal, dict(tested_families=len(delta), alpha=spend / comparisons)


def decide(
    policy, rows, panel, k, alpha, comparisons, total, remaining, history, tolerance
):
    """A look includes all observations to date. A sandbox is never a nomination."""
    evidence = fingerprint(
        [
            VERSION,
            policy,
            rows,
            panel,
            k,
            alpha,
            comparisons,
            total,
            remaining,
            history,
            tolerance,
        ]
    )
    if (
        remaining < 0
        or len(rows) != 2 * k * len(panel)
        or any(r.get("hard_failure") or r.get("receipt") is False for r in rows)
    ):
        raise ValueError("invalid receipt or allocation")
    changes = selection.contrasts(rows, "parent", "child", panel, k)
    counts = {t["id"]: [0, 0] for t in panel}
    if len(counts) != len(panel):
        raise ValueError("duplicate task")
    for r in rows:
        counts[r["task"]][int(r["arm"] == "child")] += r["passed"]
    pairs = list(map(tuple, counts.values()))
    signal, details = assess(policy, pairs, k, alpha, comparisons, total, tolerance)
    # Preserve every fixed-look guard, also on the screened-out families.
    full = control(rows, panel, k, alpha, comparisons)
    holds = list(full["holds"])
    result = full
    if policy == "hybrid" and len(panel) == total:
        confirm = panel[schedule(policy, total)[0] :]
        ids = {t["id"] for t in confirm}
        result = control(
            [r for r in rows if r["task"] in ids], confirm, k, alpha, comparisons
        )
        holds += result["holds"]
    if policy in ("paired", "stability") and signal != full["signal"]:
        raise ValueError("paired decision drift")
    if signal == "continue" and remaining < (total - len(panel)) * 2 * k:
        holds.append("exhausted allocation")
    action = "reject"
    if not holds:
        if signal == "gain":
            action = "nominate"
        elif signal == "continue":
            action = "request"
    return dict(
        result,
        policy=policy,
        version=VERSION,
        signal=signal,
        action=action,
        nominate=action == "nominate",
        sandbox=signal == "explore" and not holds,
        holds=sorted(set(holds)),
        reason=", ".join(holds) or signal,
        evidence=evidence,
        details=details,
        family_changes=changes,
    )
