"""Family-paired development decisions, distinct from the release policy."""

from collections import Counter
from statistics import mean
from math import isfinite, log, sqrt
from paired import rule
from eval_suite.comparison import _bounds


def noise(rows, tasks, k, alpha):
    # Conditional randomized sign distribution from the two unchanged versions.
    d = contrasts(rows, "baseline", "control", tasks, k)
    mass = Counter()
    for x, n in rule.distribution(
        tuple(sorted(Counter(abs(x) for x in d if x).items()))
    ):
        mass[abs(x)] += n
    total = sum(mass.values())
    acc = 0
    for x in sorted(mass):
        acc += mass[x]
        if acc >= (1 - alpha) * total:
            return x / (k * len(tasks))
    raise ValueError("missing control")


def contrasts(rows, old, new, tasks, k):
    if len({t["family"] for t in tasks}) != len(tasks) or not tasks:
        raise ValueError("need independent families")
    ids = {t["id"] for t in tasks}
    selected = [r for r in rows if r["arm"] in (old, new) and r["task"] in ids]
    slots = {(r["task"], r["arm"], r["repeat"]): r for r in selected}
    if len(slots) != len(selected) or set(slots) != {
        (t, a, b) for t in ids for a in (old, new) for b in range(k)
    }:
        raise ValueError("incomplete matched block")
    for r in selected:
        if (
            r["status"] not in ("pass", "fail", "missing_edit")
            or r["passed"] is not (r["status"] == "pass")
            or type(r["tokens"]) is not int
            or r["tokens"] <= 0
        ):
            raise ValueError("invalid grade or cost")
    return [
        sum(
            int(slots[t, new, b]["passed"]) - int(slots[t, old, b]["passed"])
            for b in range(k)
        )
        for t in sorted(ids)
    ]


def compare(rows, old, new, tasks, k, alpha, comparisons):
    delta = contrasts(rows, old, new, tasks, k)
    ids = {t["id"] for t in tasks}
    pair = [
        dict(r, arm="old" if r["arm"] == old else "new", block=r["repeat"])
        for r in rows
        if r["arm"] in (old, new) and r["task"] in ids
    ]
    cases = [dict(t, area=t.get("area", "cpp")) for t in tasks]
    report = rule.assess(cases, pair, looks=((k, alpha),), proposals=comparisons)
    if "tokens" not in report:
        report.update(
            tokens={"old": 0, "new": 0},
            delta=0,
            p_gain=None,
            holds=[report.get("reason", "hard failure")],
        )
    # Exactly one equally repeated task per family makes both cost comparisons identical.
    report["weighted_token_delta"] = (
        report["tokens"]["new"] - report["tokens"]["old"]
    ) / (k * len(delta))
    return report


def efficient(before, after, old_tokens, new_tokens):
    if any(type(n) is not int or n < 0 for n in (before, after)):
        raise ValueError("invalid verified count")
    if any(not isfinite(t) or t <= 0 for t in (old_tokens, new_tokens)):
        raise ValueError("invalid token charge")
    if not before:
        return after > 0 and new_tokens <= old_tokens
    return after > 0 and new_tokens * before <= old_tokens * after


def common_holds(
    scores, best, tolerance, loss, expensive, violation, *, provisional=False
):
    holds = []
    for name in ("baseline", "parent", "best"):
        if loss[name]:
            holds.append("protected loss against " + name)
        floor = scores[name]
        if provisional:
            floor -= tolerance
        if scores["child"] < floor:
            holds.append("development decline against " + name)
        if expensive[name] and not provisional:
            holds.append("cost against " + name)
    if violation:
        holds.append("budget or hard violation")
    if scores["child"] < best - tolerance:
        holds.append("historical floor")
    return holds


def screen(rows, tasks, k, best, tolerance, *, provisional=False):
    controls = ("baseline", "parent", "best")
    active = [t for t in tasks if not t["protected"]]
    protected = [t for t in tasks if t["protected"]]
    if not protected or not active:
        raise ValueError("missing retention or development")
    loss, expensive = {}, {}
    for name in controls:
        contrasts(rows, name, "child", active, k)
        loss[name] = min(contrasts(rows, name, "child", protected, k)) < 0
        expensive[name] = sum(r["tokens"] for r in rows if r["arm"] == "child") > sum(
            r["tokens"] for r in rows if r["arm"] == name
        )
    violation = any(
        r.get("over_reference") or r.get("hard_failure") or r.get("receipt") is False
        for r in rows
    )
    if provisional:
        anchors = {t["id"] for t in protected}
        violation |= any(not r["passed"] for r in rows if r["task"] in anchors)
    ids = {t["id"] for t in active}
    scores = {
        a: mean(int(r["passed"]) for r in rows if r["arm"] == a and r["task"] in ids)
        for a in (*controls, "child")
    }
    holds = common_holds(scores, best, tolerance, loss, expensive, violation)
    result = dict(scores=scores, holds=holds)
    if provisional:
        result["branch_holds"] = common_holds(
            scores, best, tolerance, loss, expensive, violation, provisional=True
        )
    return result


def advance(state, candidate, common, paired, *, inherit=True, can_extend=False):
    holds = list(common["holds"])
    if paired and "stability" in paired:
        holds.extend(paired["stability"]["regressions"])
    if (
        paired is None
        or not paired["nominate"]
        or paired["holds"]
        or paired["signal"] != "gain"
    ):
        holds.append("no qualifying paired gain")
    result = state.copy()
    if not holds:
        if inherit:
            result["parent"] = candidate
        result["accepted"] = state["accepted"] + [candidate]
        if common["scores"]["child"] > state["high"]:
            result.update(high=common["scores"]["child"], best=candidate)
    provisional = False
    if inherit and can_extend and holds and paired:
        audit = paired.get("stability")
        if audit is None:
            provisional = (
                not common["holds"]
                and not paired["holds"]
                and paired.get("sandbox", False)
            )
        else:
            provisional = (
                audit["eligible"]
                and not common["branch_holds"]
                and paired["signal"] not in ("harm", "veto", "invalid")
                and not set(paired["holds"]).difference({"increased tokens"})
            )
    return dict(holds=holds, state=result, accepted=not holds, provisional=provisional)


def feasibility(alpha, k, protected, candidates, private_n, effect):
    if not (
        0 < alpha <= 0.05
        and k >= 3
        and protected >= 1
        and candidates >= 1
        and private_n > 0
        and 0 < effect <= 1
    ):
        raise ValueError("invalid design")
    level = alpha / (2 * 3 * candidates * (2 + protected))
    return dict(
        protected_perfect_possible=_bounds(1, k, 1, level)[0] >= 0,
        protected_tie_possible=_bounds(0, k, 1, level)[0] >= 0,
        private_perfect_possible=_bounds(1, private_n, 1, alpha / 4)[0] > 0,
        quality_half_width=sqrt(2 * log(8 / alpha) / private_n),
        minimum_families=int(2 * log(8 / alpha) / effect**2) + 1,
        quality_possible=_bounds(effect, private_n, 1, alpha / 4)[0] > 0,
    )
