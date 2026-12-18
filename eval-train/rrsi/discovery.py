"""One locked finalist. Pure decision functions never see synthetic effects."""

from collections import Counter
from math import exp
from random import Random

from paired import rule
from . import branches as b
from .validation_policy import by_area, evaluate
from .validation_receipts import AREAS, Limit, World

# (additional ordinary, additional protected) disjoint, balanced blocks.
BLOCKS = ((0, 24), (420, 156), (540, 360))
PROFILES = ("compact", "intermediate", "full")
CAPS = (3009, 6465, 11865)
LANE = "branch_recursive"


class Rank:
    """Advance at most one positive, protected finalist. Never pool final evidence."""

    defer_cost = True

    def __init__(self, observations, pooled):
        self.observations = observations
        self.pooled = pooled

    def select(self, archive, measure):
        first = {}
        for item in archive:
            first.setdefault(item.name.split("_")[0], item)
        if not 1 <= len(first) <= 2:
            raise ValueError("wrong cohort count")
        scores = measure("validation", 2, list(first.values()))
        base = scores[b.ROOT]
        choices = []
        for item in first.values():
            x = scores[item.name]
            gain = sum(b.delta(base, x))
            if x.protected < base.protected or gain <= 0:
                continue
            if self.pooled:
                gain += self.observations[item.name]
            choices.append((-gain, x.tokens, item.name))
        return min(choices)[2] if choices else b.ROOT


def paired_gain(delta):
    """Same acceptance as rule.screen at a single fixed look, including large n."""
    if not delta or any(type(d) is not int or abs(d) > b.K for d in delta):
        raise ValueError("invalid family difference")
    observed = sum(delta)
    if observed < rule.PLANNING_GAIN * b.K * len(delta):
        return False
    # Conditional on magnitudes, signs are independent under the sharp null.
    # A conservative bound certifies only clear gains. Avoid float * 2**n.
    squares = sum(d * d for d in delta)
    if exp(-(observed**2) / (2 * squares)) < b.ALPHA:
        return True
    return rule.tail(delta) <= b.ALPHA


def decide(groups, base_tokens, child_tokens, base_protected, child_protected):
    """A nomination here is always offline, never a release or parent receipt."""
    if len(groups) != len(AREAS) or len({len(g) for g in groups}) != 1:
        raise ValueError("incomplete capability panel")
    if any(type(n) is not int or n <= 0 for n in (base_tokens, child_tokens)):
        raise ValueError("unsettled final cost")
    if type(base_protected) is not bool or type(child_protected) is not bool:
        raise ValueError("unresolved protected check")
    delta = [v for g in groups for v in g]
    signal = paired_gain(delta)
    cost = child_tokens <= base_tokens
    worst = min(map(sum, groups))
    eligible = signal and cost and worst >= 0
    return Counter(
        signal=signal,
        cost_ok=cost,
        quality_and_cost=signal and cost,
        area_ok=worst >= 0,
        before_protection=eligible,
        protected_loss=not child_protected,
        unstable=not base_protected,
        nominated=eligible and base_protected and child_protected,
        worst_observed=worst / (len(groups[0]) * b.K),
    )


def risks(case, rng, protected):
    """Failures within an affected protected family may be completely dependent."""
    if case == "cluster":
        return True, rng.binomialvariate(protected // 6, 0.05) == 0
    if case == "intermittent":
        return True, rng.binomialvariate(protected * b.K, 0.05) == 0
    return case != "unstable", case != "protected"


def guard_price(pool, n):
    # No claim of new families: clone paired charge schedules of successful
    # attempts by area. Their outcomes are challenged independently.
    bill = Counter(slots=2 * n * b.K)
    for area in AREAS:
        rows = pool.donors[area, "pass"]
        for j in range(n * b.K // 6):
            x = rows[j % len(rows)]
            bill.update(tokens=2 * x.tokens, calls=2 * x.calls, seconds=2 * x.seconds)
    return bill


class Discovery(World):
    def __init__(self, pool, case, seed, generator):
        super().__init__(
            pool, "save10" if case in ("cluster", "unstable") else case, seed, generator
        )
        self.challenge = case
        self.more = {}

    def start(self):
        super().start()
        self.observations = Counter()

    def measure(self, stage, i, names):
        ids, scores = super().measure(stage, i, names)
        if stage in ("screen", "recheck"):
            for k, x in scores.items():
                if k != b.ROOT:
                    self.observations[k] += sum(b.delta(scores[b.ROOT], x))
        return ids, scores

    def additional(self, j, n, name):
        if self.locked != name or name == b.ROOT:
            raise ValueError("confirmation before lock")
        # Disjoint, non-overlapping RNG streams, with matched family draws.
        if j not in self.more:
            self.more[j] = World(
                self.pool,
                self.case,
                self.seed // 10000 + 1000000000 * j,
                self.generator,
            )
        extra = self.more[j]
        extra.target = self.target
        extra.good = self.good
        extra.ids = self.ids.copy()
        extra.depth = self.depth.copy()
        extra.locked = name
        pair = tuple(extra.score(8, k, n) for k in (b.ROOT, name))
        for x in pair:
            if not x.violation:
                x.validate(n, 0)
        return pair

    def control(self, policy, tolerance):
        r = evaluate(self, LANE, policy, tolerance)
        if self.challenge in ("cluster", "unstable"):
            # Old schedule has no probes for the extra hidden contract.
            r.update(unsafe=r["nominated"], useful=-r["useful"])
        return r

    def run(self, tolerance, pooled, prices):
        self.start()
        try:
            result = b.tournament(
                self, LANE, tolerance, review=Rank(self.observations, pooled)
            )
        except Limit:
            return [Counter(self.bill, interrupted=1) for _ in BLOCKS]
        name = result["finalist"]
        if self.bill["slots"] != result["slots"] or name != self.locked:
            raise ValueError("invalid search accounting")
        if name == b.ROOT:
            return [self.bill.copy() for _ in BLOCKS]
        initial = self.observed["confirmation"]
        groups = [[] for _ in AREAS]
        old = new = 0
        protected_ok = anchor_ok = True
        rng = Random(self.seed + 6200 + self.ids[name])
        outcomes = []
        self.bill["locked"] = 1
        # This loop prices separate fixed plans. No decision determines whether
        # a longer plan runs, and the same nominee is locked for all of them.
        for j, (n, m) in enumerate(BLOCKS):
            if self.bill["overrun"]:
                outcomes.append(Counter(self.bill, interrupted=1))
                continue
            if j == 0:
                pair = initial[b.ROOT], initial[name]
            else:
                pair = self.additional(j, n, name)
                for x in pair:
                    self.bill.update(
                        slots=n * 3,
                        tokens=x.tokens,
                        calls=x.calls,
                        seconds=x.seconds,
                        wrong=x.wrong,
                        missing=x.missing,
                    )
                if any(x.violation for x in pair):
                    self.bill["overrun"] = 1
                    outcomes.append(Counter(self.bill, interrupted=1))
                    continue
            self.bill.update(prices[j])
            if self.bill["slots"] > CAPS[j]:
                raise ValueError("assignment ceiling")
            a, z = pair
            old += a.tokens
            new += z.tokens
            self.bill.update(
                incumbent_passes=sum(a.counts), candidate_passes=sum(z.counts)
            )
            for g, block in zip(groups, by_area(b.delta(a, z)), strict=True):
                g.extend(block)
            stable, clean = risks(self.challenge, rng, m)
            anchor_ok &= stable
            protected_ok &= clean
            r = self.bill.copy()
            r.update(decide(groups, old, new, anchor_ok, protected_ok))
            # Score the decision only after it has been made.
            truth = self.latent(name, True)
            safe = (
                min(truth) >= 0
                and sum(truth) > 0
                and self.challenge
                not in ("protected", "intermittent", "cluster", "unstable")
            )
            r.update(
                selected_good=safe,
                useful=safe and r["nominated"],
                unsafe=not safe and r["nominated"],
                inherited=self.depth[name] > 1,
                unsafe_inherited=not safe and r["nominated"] and self.depth[name] > 1,
                final_old=old,
                final_new=new,
                area_rejections=r["quality_and_cost"] and not r["area_ok"],
            )
            outcomes.append(r)
        return outcomes
