"""Paired development selection on independently reserved, area-balanced panels."""

from collections import Counter
from dataclasses import dataclass
from functools import lru_cache
from math import isfinite
from paired import rule
from . import selection
from .validation_receipts import AREAS

REPEATS = 3
ALPHA = 0.05
ROOT = "H0"
WEIGHTS = ("uniform", "half", "focused")


@dataclass(frozen=True)
class Design:
    stages: tuple
    primary: int
    recheck: int
    protected: int
    weighting: str = "uniform"
    targets: tuple = ()
    price: str = "efficiency"

    def __post_init__(self):
        sizes = (*self.stages, self.primary, self.recheck, self.protected)
        if any(type(n) is not int or n < 1 for n in sizes):
            raise ValueError("positive family counts required")
        if any(n % len(AREAS) for n in (*self.stages, self.primary)):
            raise ValueError("unbalanced primary or screening panel")
        if self.weighting not in WEIGHTS or self.price not in ("raw", "efficiency"):
            raise ValueError("unknown ranking or price rule")
        if self.weighting == "uniform":
            if self.targets:
                raise ValueError("uniform ranking takes no targets")
        elif (
            not isinstance(self.targets, (tuple, list))
            or len(self.targets) != 2
            or len(set(self.targets).intersection(AREAS)) != 2
        ):
            raise ValueError("predeclare two distinct areas for targeted ranking")

    def capacity(self, count):
        sizes = []
        while count > 1:
            sizes.append(count + 1)
            count = (count + 1) // 2
        if count != 1 or len(sizes) != len(self.stages):
            raise ValueError("schedule must reduce the candidate pool to one")
        screening = sum((n + 1) * arms * REPEATS for n, arms in zip(self.stages, sizes))
        return screening + 2 * (
            REPEATS * (self.primary + self.recheck) + self.protected
        )

    def weights(self):
        if self.weighting == "uniform":
            return (1,) * len(AREAS)
        if self.weighting == "half":
            return tuple(1 + int(a in self.targets) for a in AREAS)
        return tuple(int(a in self.targets) for a in AREAS)


@dataclass(frozen=True)
class Grade:
    counts: tuple
    tokens: int
    protected_ok: bool = True

    def validate(self, size):
        if len(self.counts) != size or any(
            type(n) is not int or not 0 <= n <= REPEATS for n in self.counts
        ):
            raise ValueError("invalid family counts")
        if (
            type(self.tokens) is not int
            or self.tokens <= 0
            or type(self.protected_ok) is not bool
        ):
            raise ValueError("unresolved charge or protection")


def differences(old, new, size):
    old.validate(size)
    new.validate(size)
    width = size // len(AREAS)
    values = tuple(b - a for a, b in zip(old.counts, new.counts, strict=True))
    return tuple(values[i : i + width] for i in range(0, size, width))


def cut(grades, cumulative, design, limits):
    size, tolerance, last = limits
    old = grades[ROOT]
    old.validate(size)
    if not old.protected_ok:
        return []
    weights = design.weights()
    ranking = []
    for name, grade in grades.items():
        if name == ROOT:
            continue
        groups = differences(old, grade, size)
        gain = sum(grade.counts) - sum(old.counts)
        if (
            not grade.protected_ok
            or gain / (REPEATS * size) < -tolerance
            or (last and gain <= 0)
        ):
            continue
        score, cost = cumulative.get(name, (0, 0))
        score += sum(sum(g) * w for g, w in zip(groups, weights, strict=True))
        cost += grade.tokens
        cumulative[name] = score, cost
        ranking.append((-score, cost, name))
    keep = len(grades) // 2
    return [name for _, _, name in sorted(ranking)[:keep]]


@lru_cache(maxsize=16384)
def tail_mass(histogram, observed):
    """Count signed sums exactly. Each polynomial coefficient fits in n+1 bits."""
    width = 1 + sum(histogram)
    total = sum(i * n for i, n in enumerate(histogram, 1))
    polynomial = 1
    for i, n in enumerate(histogram, 1):
        if n:
            polynomial *= ((1 << (i * width)) + 1) ** n
    start = (total + observed) // 2
    mass = (polynomial >> (start * width)) % ((1 << width) - 1)
    return mass, 1 << (width - 1)


def probability(delta):
    sizes = Counter(abs(x) for x in delta if x)
    if not sizes:
        return 1.0
    histogram = tuple(sizes[i] for i in range(1, max(sizes) + 1))
    numerator, denominator = tail_mass(histogram, sum(delta))
    return numerator / denominator


def assess(old, new, design, floor):
    if not isfinite(floor) or floor > 1:
        raise ValueError("invalid historical floor")
    groups = differences(old, new, design.primary)
    weights = design.weights()
    weighted = [x * w for g, w in zip(groups, weights, strict=True) for x in g if w]
    before, after = sum(old.counts), sum(new.counts)
    area = dict(zip(AREAS, map(sum, groups), strict=True))
    weakest = min(area, key=area.get)
    holds = []
    if not old.protected_ok or not new.protected_ok:
        holds.append("protection")
    if after <= before or after / (REPEATS * design.primary) < floor:
        holds.append("aggregate")
    if sum(weighted) / (REPEATS * sum(weights) * len(groups[0])) < rule.PLANNING_GAIN:
        holds.append("planning gain")
    price_ok = selection.efficient(before, after, old.tokens, new.tokens)
    if not price_ok or (design.price == "raw" and new.tokens > old.tokens):
        holds.append("price")
    if not holds and probability(weighted) > ALPHA:
        holds.append("quality")
    if not holds and any(
        sum(g) < 0 and probability([-x for x in g]) <= ALPHA / len(groups)
        for g in groups
    ):
        holds.append("area harm")
    return dict(
        holds=holds,
        area=area,
        weakest=weakest,
        successes=[before, after],
        tokens=[old.tokens, new.tokens],
        delta=(after - before) / (REPEATS * design.primary),
    )


def choose(provider, candidates, design):
    """The provider owns the budget, verified observations and the lock."""
    if len(set(candidates)) != len(candidates) or ROOT in candidates:
        raise ValueError("duplicate candidate or root")
    capacity = design.capacity(len(candidates))
    if capacity > provider.trial_limit or not 0 <= provider.tolerance <= 1:
        raise ValueError("insufficient reservation or invalid noise")
    active = list(candidates)
    cumulative = {}
    for index, size in enumerate(design.stages):
        if not active:
            break
        grades = provider.screen(index, active, size)
        if set(grades) != {ROOT, *active}:
            raise ValueError("incomplete screening")
        last = index + 1 == len(design.stages)
        active = cut(grades, cumulative, design, (size, provider.tolerance, last))
    if len(active) > 1:
        raise ValueError("unresolved shortlist")
    selected = next(iter(active), ROOT)
    provider.freeze(selected)
    if selected == ROOT:
        return dict(winner=ROOT, accepted=False, holds=["no finalist"])
    return confirm(provider, selected, design)


def confirm(provider, selected, design):
    if not provider.protect(selected, design.protected):
        return dict(winner=selected, accepted=False, holds=["protected failure"])
    old, new = provider.primary(selected, design.primary)
    result = assess(old, new, design, provider.high - provider.tolerance)
    if not result["holds"]:
        area = result["weakest"]
        left, right = provider.recheck(selected, area, design.recheck)
        left.validate(design.recheck)
        right.validate(design.recheck)
        result["repeat_delta"] = sum(right.counts) - sum(left.counts)
        if not left.protected_ok or not right.protected_ok:
            result["holds"].append("protection")
        # For a predeclared subsystem the independent check outside the
        # target tolerates a loss smaller than the planning effect.
        margin = (
            rule.PLANNING_GAIN if design.targets and area not in design.targets else 0
        )
        result["repeat_margin"] = margin
        if (
            result["area"][area] < 0
            and result["repeat_delta"] < -margin * REPEATS * design.recheck
        ):
            result["holds"].append("repeated decline")
    return dict(result, winner=selected, accepted=not result["holds"])
