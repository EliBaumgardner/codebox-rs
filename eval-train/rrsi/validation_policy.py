"""Validation decisions see matched synthetic observations only."""

from collections import Counter
from math import log, sqrt
from paired import rule
from . import branches as b
from .validation_receipts import AREAS, Limit

CONTROL = "strict"
OPTIONS = (
    "strict",
    "aggregate",
    "fresh-strict",
    "repeat-strict",
    "fresh",
    "repeat",
    "fresh-late",
    "repeat-late",
    "fresh-positive-late",
    "repeat-positive-late",
)
CHALLENGERS = OPTIONS[4:]


def by_area(d):
    if not d or len(d) % len(AREAS):
        raise ValueError("unbalanced capability groups")
    k = len(d) // len(AREAS)
    return tuple(d[i : i + k] for i in range(0, len(d), k))


def losses(base, child):
    """Keep paired losses even when a different attempt cancels one."""
    return [
        i
        for i, (a, z) in enumerate(zip(base.passes, child.passes, strict=True))
        if a and not z
    ]


class Review:
    def __init__(self, name):
        if name not in OPTIONS:
            raise ValueError("unknown comparison")
        self.name = name
        self.schedule = name.split("-")[0]
        self.defer_cost = name.endswith("-late")
        self.strict = name.endswith("-strict")
        self.events = Counter()

    def select(self, archive, measure):
        # ranked() has already sorted each cohort by gain, cost and ID.
        items = archive
        if self.schedule != "aggregate":
            items = []
            seen = set()
            for x in archive:
                cohort = x.name.split("_")[0]
                if cohort not in seen:
                    items.append(x)
                    seen.add(cohort)
        if len(items) > (4 if self.schedule == "aggregate" else 2):
            raise ValueError("invalid shortlist")
        first = measure("validation", 2, items)
        base = first[b.ROOT]
        choices = []
        for item in items:
            x = first[item.name]
            d = b.delta(base, x)
            if (
                sum(d) > 0
                and x.protected >= base.protected
                and (self.defer_cost or x.tokens <= base.tokens)
                and (not self.strict or min(d) >= 0)
            ):
                choices.append((-sum(d), x.tokens, item.name, item))
        if not choices:
            return b.ROOT
        item = min(choices)[-1]
        name = item.name
        if self.schedule == "aggregate":
            return name
        again = measure(self.schedule, 3, [item])
        old, new = again[b.ROOT], again[name]
        d1 = b.delta(base, first[name])
        d2 = b.delta(old, new)
        repeated = [
            i
            for i, (a, c) in enumerate(zip(by_area(d1), by_area(d2)))
            if sum(a) < 0 and sum(c) < 0
        ]
        self.events.update(
            reviewed=1, second_gain=sum(d2) > 0, recurrence=bool(repeated)
        )
        for i in repeated:
            self.events["recurring_" + AREAS[i]] += 1
        if new.protected < old.protected or (
            not self.defer_cost and new.tokens > old.tokens
        ):
            return b.ROOT
        if self.strict:
            return b.lock(again)
        if repeated or ("positive" in self.name and sum(d2) <= 0):
            return b.ROOT
        return name


def final_audit(old, new):
    """Diagnostic alarms do not certify retention. No approved loss margin."""
    d = b.delta(old, new)
    groups = by_area(d)
    declines = [-sum(g) / (3 * len(g)) for g in groups]
    alarms = [
        area
        for area, g in zip(AREAS, groups)
        if sum(g) < 0
        and rule.screen([-v for v in g], 3, 0.05, True, proposals=len(AREAS)) == "gain"
    ]
    # Two-sided simultaneous bounded intervals for six areas and relative spend.
    radius = sqrt(2 * log(2 * 7 / 0.05) / len(groups[0]))
    cost_radius = 200000 * sqrt(2 * log(2 * 7 / 0.05) / len(d))
    diffs = [(v - u) / 3 for u, v in zip(old.costs, new.costs, strict=True)]
    cost = sum(diffs) / len(diffs)
    stats = Counter(
        confirmed=1,
        alarm=bool(alarms),
        worst_drop=max(declines),
        simultaneous_quality_floor=max(-1, -max(declines) - radius),
        baseline_tokens=old.tokens,
        child_tokens=new.tokens,
        baseline_passes=sum(old.counts),
        child_passes=sum(new.counts),
        cost_upper=cost + cost_radius,
        demonstrated_savings=cost + cost_radius <= 0,
        retention_supported=max(declines) + radius <= 0,
        cost_ok=cost <= 0,
        final_missing=new.missing,
        final_wrong=new.wrong,
    )
    for a in alarms:
        stats["alarm_" + a] += 1
    return stats


def evaluate(world, lane, policy, tolerance):
    world.start()
    review = None if policy == CONTROL else Review(policy)
    try:
        result = b.tournament(world, lane, tolerance, review=review)
    except Limit:
        return Counter(world.bill, interrupted=1)
    tally = world.bill.copy()
    if tally["slots"] != result["slots"] or tally["tokens"] != result["tokens"]:
        raise ValueError("meter disagreement")
    if review:
        tally.update(review.events)
    if "validation" in world.observed:
        tally["opened"] = 1
    for stage in ("validation", "fresh", "repeat"):
        if stage not in world.observed:
            continue
        data = world.observed[stage]
        base = data[b.ROOT]
        for name, x in data.items():
            if name == b.ROOT:
                continue
            lost = losses(base, x)
            tally["lost_attempts"] += len(lost)
            tally["lost_despite_tie"] += sum(
                base.counts[i // 3] == x.counts[i // 3] for i in lost
            )
            tally["lost_families"] += sum(c < 0 for c in b.delta(base, x))
    tally["inherited"] = any(x.base != b.ROOT for x in result["history"])
    name = result["finalist"]
    if name == b.ROOT:
        return tally
    data = world.observed["confirmation"]
    key = (name, world.latent(name, True))
    if key not in world.audits:
        world.audits[key] = final_audit(data[b.ROOT], data[name])
    audit = world.audits[key]
    tally.update(audit)
    candidate = result["nomination"]
    if candidate and not audit["cost_ok"]:
        raise ValueError("inconsistent final cost")
    nominate = candidate and not (policy in CHALLENGERS and audit["alarm"])
    # Latent effects are only read after all selection and cost decisions.
    truth = world.latent(name, True)
    localized = min(truth) < 0 < sum(truth)
    unsafe = localized or world.case in ("intermittent", "protected") or sum(truth) <= 0
    tally.update(
        signal=result["signal"],
        before_alarm=candidate,
        nominated=nominate,
        unsafe=nominate and unsafe,
        useful=nominate and not unsafe,
        observed_harm=bool(audit["alarm_" + AREAS[world.target]]) and localized,
        inherited_final=world.depth[name] > 1,
        inherited_unsafe=nominate and unsafe and world.depth[name] > 1,
        retained_change=nominate * sum(truth) / 6,
        retained_worst=nominate * min(truth),
    )
    return tally
